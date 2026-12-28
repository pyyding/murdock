//! Law: an import path that the project declares itself leads to the project's file it stands for, first, and never to a
//! library, whether that file is there or not. A path only a project can write (`#/x`, `@/x`) is no library's either.
//!
//! Source: found 2026-12-24 (a name of social-app's own was looked for in a library called "#").
//! Domain: `imports` of a package.json, `paths` and `baseUrl` of a tsconfig.json or jsconfig.json, written there, in one
//! that is extended (one more folder up, or shipped by a package), or in one the config is split into; with comments; a
//! path for each file or for a folder of them; two packages of one repository that have the same files and the same
//! shortcuts; the file there under any ending, as a folder's own, or gone.
//! Reference: the generator lays the files out, and knows which one it wrote the path to.
//! Production path: `peek::peek`, `peek::near`, `Index::imports_file`, `deps::imports_of`: what the card, the walk to front
//! doors and `intel deps` ask.
//! Prove it rejects: `the_check_sees_the_other_package`.

mod oracle;
mod support;

use std::path::Path;

use murdock_core::git::Git;
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{self, LINES, Peeked, Why};
use murdock_core::intel::{deps, shortcuts::Lead};
use proptest::prelude::*;
use support::tool::write;
use support::{repo, sh};

#[derive(Debug, Clone, Copy)]
enum Says {
    Package,
    Paths { file: &'static str, base: Option<&'static str>, by: By },
    Base { file: &'static str, by: By },
}

#[derive(Debug, Clone, Copy)]
enum By {
    Itself,
    Extended,
    Shipped,
    Split,
}

#[derive(Debug, Clone)]
struct Case {
    says: Says,
    /// What the path starts with, for a package.json and for the others.
    mark: (&'static str, &'static str),
    whole: bool,
    file: &'static str,
    /// Of each package.
    gone: [bool; 2],
}

fn case() -> impl Strategy<Value = Case> {
    let by = || prop_oneof![Just(By::Itself), Just(By::Extended), Just(By::Shipped), Just(By::Split)];
    let config = || prop_oneof![Just("tsconfig.json"), Just("jsconfig.json")];
    let base = prop_oneof![Just(None), Just(Some(".")), Just(Some("./src")), Just(Some(".."))];
    let says = prop_oneof![
        Just(Says::Package),
        (config(), base, by()).prop_map(|(file, base, by)| Says::Paths { file, base, by }),
        (config(), by()).prop_map(|(file, by)| Says::Base { file, by }),
    ];
    let mark = (
        proptest::sample::select(&["#", "#/", "#lib/", "#a-b/"][..]),
        proptest::sample::select(&["@/", "~/", "#/", "@app/", "@/lib-", "src-of/", "@"][..]),
    );
    let file = proptest::sample::select(
        &["money.ts", "money.tsx", "money.js", "money/index.ts", "money.d.ts", "money.web.tsx"][..],
    );
    let gone = proptest::array::uniform2(proptest::bool::weighted(0.25));
    (says, mark, any::<bool>(), file, gone).prop_map(|(says, mark, whole, file, gone)| {
        // `baseUrl` names no path, so of one with no file there nobody knows whose it is.
        let gone = gone.map(|gone| gone && !matches!(says, Says::Base { .. }));
        Case { says, mark, whole, file, gone }
    })
}

/// Lays out the package at `at`, and gives the path its page imports the file by.
fn lay_out(root: &Path, at: &str, case: &Case, gone: bool) -> String {
    let there = "src/deep/lib";
    let (config, written) = match case.says {
        Says::Package => {
            let (key, to, written) = named(case, case.mark.0, &format!("./{there}"));
            let text = format!(
                r#"{{"name": "x", "imports": {{"{key}": {{"types": "{to}", "default": "./dist/none.js"}}}}}}"#
            );
            write(root, &format!("{at}/package.json"), &text);
            (None, written)
        }
        Says::Paths { file, base, by } => {
            let to = match base {
                None | Some(".") => format!("./{there}"),
                Some("./src") => "deep/lib".to_string(),
                _ => format!("{}/{there}", at.rsplit('/').next().unwrap()),
            };
            let (key, to, written) = named(case, case.mark.1, &to);
            let base = base.map(|b| format!(r#""baseUrl": "{b}","#)).unwrap_or_default();
            let options = format!(r#"{base} "paths": {{ /* ours */ "{key}": ["{to}", ], }},"#);
            (Some((file, by, options)), written)
        }
        Says::Base { file, by } => {
            (Some((file, by, r#""baseUrl": "./src","#.to_string())), "deep/lib/money".to_string())
        }
    };
    if let Some((file, by, options)) = config {
        let holds = format!("{{ // what https://x.dev says\n  \"compilerOptions\": {{ {options} }},\n}}\n");
        let holder = match by {
            By::Itself => format!("{at}/{file}"),
            By::Extended => {
                write(root, &format!("{at}/{file}"), r#"{"extends": ["./gone.json", "./base"]}"#);
                format!("{at}/base.json")
            }
            By::Shipped => {
                write(
                    root,
                    &format!("{at}/node_modules/@acme/conf/{file}"),
                    r#"{"extends": "../../../base.json"}"#,
                );
                write(root, &format!("{at}/{file}"), format!(r#"{{"extends": "@acme/conf/{file}"}}"#));
                format!("{at}/base.json")
            }
            By::Split => {
                write(
                    root,
                    &format!("{at}/{file}"),
                    r#"{"files": [], "references": [{"path": "./app.json"}]}"#,
                );
                format!("{at}/app.json")
            }
        };
        write(root, &holder, &holds);
    }
    let page = format!(
        "import {{ toCents }} from '{written}';\n\nexport function page() {{\n  return toCents(1);\n}}\n"
    );
    write(root, &format!("{at}/src/pages/deeper/page.tsx"), &page);
    // What stands beside a file and is never imported by its name.
    for beside in ["money.test.tsx", "money.config.js", "money.module.css.d.ts"] {
        write(root, &format!("{at}/{there}/{beside}"), "export function toCents() {}\n");
    }
    if !gone {
        let text = format!("export function toCents(n: number) {{\n  return n; // {at}\n}}\n");
        write(root, &format!("{at}/{there}/{}", case.file), &text);
    }
    written
}

/// A shortcut to the folder `to` or to its file alone: its key, what it stands for, and the path that means the file.
fn named(case: &Case, mark: &str, to: &str) -> (String, String, String) {
    match case.whole {
        true => (format!("{mark}*"), format!("{to}/*"), format!("{mark}money")),
        false => (format!("{mark}the-money"), format!("{to}/money"), format!("{mark}the-money")),
    }
}

fn leads_there(found: &Peeked, file: &str) -> Result<(), TestCaseError> {
    let first = found.found.first().map(|d| (d.path.as_str(), d.why, d.library.is_some()));
    prop_assert_eq!(first, Some((file, Why::Imported, false)), "{:?}", found.nothing);
    Ok(())
}

fn asked(git: &Git, from: &str) -> (Peeked, Index) {
    let index = Index::build(git).unwrap();
    (peek::peek(git, &index, "toCents", Some(from), None, None, LINES), index)
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 128, ..oracle::config() })]

    #[test]
    fn a_shortcut_of_the_project_never_names_a_library(case in case()) {
        let (_tmp, work, git) = repo();
        for (at, gone) in ["packages/one", "packages/two"].into_iter().zip(case.gone) {
            lay_out(&work, at, &case, gone);
        }
        std::fs::write(work.join(".gitignore"), "node_modules\n").unwrap();
        sh(&work, &["add", "-A"]);
        let both = [("packages/one", "packages/two"), ("packages/two", "packages/one")];
        for ((at, other), gone) in both.into_iter().zip(case.gone) {
            let from = format!("{at}/src/pages/deeper/page.tsx");
            let file = |at: &str| format!("{at}/src/deep/lib/{}", case.file);
            let (found, index) = asked(&git, &from);
            prop_assert!(found.library.is_none(), "{:?}", found.library);
            let imports = deps::imports_of(&work, &from);
            prop_assert_eq!(imports.len(), 1);
            let near = peek::near(&git, &from, "toCents", None, None, LINES);
            let lines = &index.files[&from].imports;
            prop_assert!(!index.imports_file(lines, &from, &file(other)), "the other package's");
            if gone {
                prop_assert!(matches!(imports[0].2, Lead::Gone(_)), "{:?}", imports);
                prop_assert!(found.found.iter().all(|d| d.why != Why::Imported), "{:?}", found.found);
                let says = near.nothing.unwrap_or_default();
                prop_assert!(says.contains("there is no such file"), "{}", says);
                prop_assert!(near.library.is_none(), "{:?}", near.library);
                continue;
            }
            leads_there(&found, &file(at))?;
            prop_assert!(near.library.is_none(), "{:?}", near.library);
            prop_assert!(matches!(&imports[0].2, Lead::File { path, .. } if *path == file(at)), "{:?}", imports);
            prop_assert!(index.imports_file(lines, &from, &file(at)));
        }
    }
}

#[test]
fn the_check_sees_the_other_package() {
    let (_tmp, work, git) = repo();
    let case =
        Case { says: Says::Package, mark: ("#/", "@/"), whole: true, file: "money.ts", gone: [false; 2] };
    lay_out(&work, "packages/one", &case, false);
    sh(&work, &["add", "-A"]);
    let (found, _) = asked(&git, "packages/one/src/pages/deeper/page.tsx");
    assert!(leads_there(&found, "packages/one/src/deep/lib/money.ts").is_ok());
    assert!(leads_there(&found, "packages/two/src/deep/lib/money.ts").is_err());
}

#[test]
fn a_path_no_library_can_have_is_none() {
    let (_tmp, work, git) = repo();
    write(&work, "src/a.ts", "import { sum } from '@/lib/sum';\nimport { z } from 'zod';\nsum(z);\n");
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let ask = |name| peek::peek(&git, &index, name, Some("src/a.ts"), None, None, LINES);
    let sum = ask("sum");
    assert!(sum.library.is_none(), "{:?}", sum.library);
    assert!(sum.nothing.unwrap().contains("a shortcut of this project"));
    assert_eq!(ask("z").library.unwrap().package.as_deref(), Some("zod"));
}

/// Two files the page imports from declare the name, and the one it takes the name from is not the first by its path.
#[test]
fn the_import_that_brings_the_name_says_which_file() {
    let (_tmp, work, git) = repo();
    write(&work, "package.json", r##"{"imports": {"#/*": "./src/*"}}"##);
    write(&work, "src/analytics.ts", "const logger = 1;\nexport const track = logger;\n");
    write(&work, "src/logger/index.ts", "export const logger = { info() {} };\n");
    let page =
        "import { track } from '#/analytics';\nimport { logger } from '#/logger';\nlogger.info(track);\n";
    write(&work, "src/page.ts", page);
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let found = peek::peek(&git, &index, "logger", Some("src/page.ts"), None, None, LINES);
    leads_there(&found, "src/logger/index.ts").unwrap();
}

/// `next.config.js` beside `baseUrl` is not what `next` means.
#[test]
fn a_library_s_config_file_is_not_the_library() {
    let (_tmp, work, git) = repo();
    write(&work, "tsconfig.json", r#"{"compilerOptions": {"baseUrl": "."}}"#);
    write(&work, "next.config.js", "module.exports = {};\n");
    write(&work, "next.css", "a {}\n");
    write(&work, "node_modules/next/index.d.ts", "export type NextPage = () => void;\n");
    write(
        &work,
        "src/a.ts",
        "import type { NextPage } from 'next';\nexport const page: NextPage = () => {};\n",
    );
    let near = peek::near(&git, "src/a.ts", "NextPage", None, None, LINES);
    assert_eq!(near.found[0].library.as_ref().unwrap().package, "next", "{near:?}");
}

/// A `mod.ts` is a file like any other to TypeScript.
#[test]
fn a_file_called_mod_is_no_folder_s_own() {
    let (_tmp, work, git) = repo();
    write(&work, "tsconfig.json", r#"{"compilerOptions": {"paths": {"@/*": ["./src/*"]}}}"#);
    write(&work, "src/lib/mod.ts", "export function toCents() {}\n");
    write(&work, "src/a.ts", "import { toCents } from '@/lib/mod';\ntoCents();\n");
    sh(&work, &["add", "-A"]);
    leads_there(&asked(&git, "src/a.ts").0, "src/lib/mod.ts").unwrap();
}

/// Node lets a package give a library a name of its own.
#[test]
fn a_shortcut_that_stands_for_a_library_is_that_library() {
    let (_tmp, work, git) = repo();
    write(&work, "package.json", r##"{"imports": {"#dates": "date-fns"}}"##);
    write(&work, "node_modules/date-fns/index.d.ts", "export declare function addDays(n: number): Date;\n");
    write(&work, "src/a.ts", "import { addDays } from '#dates';\naddDays(1);\n");
    let near = peek::near(&git, "src/a.ts", "addDays", None, None, LINES);
    assert_eq!(near.found[0].library.as_ref().unwrap().package, "date-fns", "{near:?}");
}

/// `"*": ["types/*"]` is asked first of every path, and a library keeps its name.
#[test]
fn a_shortcut_for_every_path_leaves_the_libraries_be() {
    let (_tmp, work, git) = repo();
    write(
        &work,
        "tsconfig.json",
        r#"{"compilerOptions": {"baseUrl": ".", "paths": {"*": ["types/*"], "ui": ["gone/ui"]}}}"#,
    );
    write(&work, "types/ours.d.ts", "export declare function ours(): void;\n");
    write(&work, "node_modules/ui/index.d.ts", "export declare function button(): void;\n");
    write(
        &work,
        "src/a.ts",
        "import { ours } from 'ours';\nimport { z } from 'zod';\nimport { button } from 'ui';\n",
    );
    sh(&work, &["add", "src", "types"]);
    let index = Index::build(&git).unwrap();
    let ask = |name| peek::peek(&git, &index, name, Some("src/a.ts"), None, None, LINES);
    leads_there(&ask("ours"), "types/ours.d.ts").unwrap();
    assert_eq!(ask("z").library.unwrap().package.as_deref(), Some("zod"));
    assert_eq!(ask("button").found[0].library.as_ref().unwrap().package, "ui");
}
