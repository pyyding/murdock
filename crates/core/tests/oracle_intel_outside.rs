//! Law: a name that an import binds to a library, or that stands on one, is never answered with a declaration of the
//! project's; one that comes from the project itself always has its declaration among the answers.
//!
//! Source: decided 2026-12-25: a name from a library never shows the project's own thing of that name, as a wrong answer is
//! worse than none.
//! Domain: a project in each of seven languages, and in it any of: a file, a type's field and a method of the same name,
//! in the same language and in another; the library on the machine or not. The name comes from a library by name, by a
//! path within it, renamed, on the library itself, or from the standard library; or from the project by a file, a
//! shortcut, a workspace package, its own published name, or a file that hands it on; and the file that asks may declare
//! it again itself.
//! Reference: which of them the import was written as.
//! Production path: `peek::peek` and `peek::near`, behind the card, `intel peek` and the phone.
//! Prove it rejects: `the_check_sees_a_namesake`.

mod oracle;
mod support;

use murdock_core::git::Git;
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{self, Declaration, LINES};
use proptest::prelude::*;
use support::{repo, sh, tool};

const NAMES: [&str; 2] = ["View", "parse"];

/// How a file comes by the name: what it writes, and which file of the project declares it, none for a library's.
struct Way(&'static str, Option<&'static str>);

struct Written {
    ending: &'static str,
    /// The file that asks.
    asks: &'static str,
    /// What makes it a project, and the files that declare the name or hand it on.
    project: &'static [(&'static str, &'static str)],
    /// A file of the same language that declares the name, as something of its own, a field and a method.
    namesakes: [&'static str; 3],
    /// The asking file's own declaration of it, where one is allowed beside the import.
    again: Option<&'static str>,
    /// The library on this machine.
    installed: Option<(&'static str, &'static str)>,
    ways: &'static [Way],
}

const NODE: &[(&str, &str)] = &[
    (
        "package.json",
        "{\n  \"name\": \"acme\",\n  \"imports\": {\"#/*\": \"./src/*\"},\n  \"dependencies\": {\n    \"glasswork\": \"^1.0.0\",\n    \"@glass/core\": \"2.1.0\",\n    \"@acme/ui\": \"workspace:*\",\n    \"@acme/old\": \"1.0.0\"\n  }\n}\n",
    ),
    ("packages/ui/package.json", "{\n  \"name\": \"@acme/ui\"\n}\n"),
    ("packages/old/package.json", "{\n  \"name\": \"@acme/old\"\n}\n"),
    ("src/hands.ts", "export { NAME } from './own';\n"),
    ("src/own.ts", "export const NAME = 1;\n"),
    ("packages/ui/index.ts", "export const NAME = 1;\n"),
    ("packages/old/index.ts", "export const NAME = 1;\n"),
];

const LANGUAGES: [Written; 7] = [
    Written {
        ending: "ts",
        asks: "src/deep/ask.ts",
        project: NODE,
        namesakes: [
            "export type NAME = string;\n",
            "export class Holder {\n  NAME = 1;\n}\n",
            "export class Doer {\n  NAME() {}\n}\n",
        ],
        again: Some("function NAME() {}\n"),
        installed: Some(("node_modules/glasswork/index.d.ts", "export declare const NAME: number;\n")),
        ways: &[
            Way("import { NAME } from 'glasswork';\nuse(NAME);\n", None),
            Way("import type { Thing, NAME } from 'glasswork/deep';\nuse(NAME);\n", None),
            Way("import NAME from '@glass/core';\nuse(NAME);\n", None),
            Way("import { Other as NAME } from 'node:fs';\nuse(NAME);\n", None),
            Way("import * as Glass from 'glasswork';\nuse(Glass.NAME);\n", None),
            Way("import Glass from 'glasswork';\nuse(Glass.NAME);\n", None),
            Way("import { NAME } from '../own';\nuse(NAME);\n", Some("src/own.ts")),
            Way("import { NAME } from '../hands';\nuse(NAME);\n", Some("src/own.ts")),
            Way("import { NAME } from '#/own';\nuse(NAME);\n", Some("src/own.ts")),
            Way("import { NAME } from '@acme/ui';\nuse(NAME);\n", Some("packages/ui/index.ts")),
            Way("import { NAME } from '@acme/old';\nuse(NAME);\n", Some("packages/old/index.ts")),
            Way("import * as Own from '@acme/ui';\nuse(Own.NAME);\n", Some("packages/ui/index.ts")),
            Way("import { NAME } from 'src/own';\nuse(NAME);\n", Some("src/own.ts")),
        ],
    },
    Written {
        ending: "js",
        asks: "src/deep/ask.js",
        project: NODE,
        namesakes: [
            "export const NAME = 1;\n",
            "export const holder = {\n  NAME: 1,\n};\n",
            "export class Doer {\n  NAME() {}\n}\n",
        ],
        again: None,
        installed: Some(("node_modules/glasswork/index.js", "function NAME() {}\n")),
        ways: &[
            Way("const { NAME } = require('glasswork');\nuse(NAME);\n", None),
            Way("const { other: NAME } = require('glasswork');\nuse(NAME);\n", None),
            Way("const NAME = require('@glass/core/deep');\nuse(NAME);\n", None),
            Way("const Glass = require('glasswork');\nuse(Glass.NAME);\n", None),
            Way("const fs = require('fs');\nuse(fs.NAME);\n", None),
            Way("const { NAME } = require('../own');\nuse(NAME);\n", Some("src/own.ts")),
            Way("const { NAME } = require('@acme/ui');\nuse(NAME);\n", Some("packages/ui/index.ts")),
        ],
    },
    Written {
        ending: "py",
        asks: "src/app/deep/ask.py",
        project: &[
            ("src/app/__init__.py", "from app.own import NAME\n"),
            ("src/app/own.py", "def NAME():\n    pass\n"),
            ("src/app/deep/__init__.py", ""),
            ("src/app/glasswork.py", ""),
            ("scripts/helpers.py", "def NAME():\n    pass\n"),
            ("src/app/deep/beside.py", "def NAME():\n    pass\n"),
            ("__init__.py", ""),
            ("top.py", "def NAME():\n    pass\n"),
        ],
        namesakes: [
            "class NAME:\n    pass\n",
            "class Holder:\n    NAME: int = 1\n",
            "class Doer:\n    def NAME(self):\n        pass\n",
        ],
        again: Some("def NAME():\n    pass\n\n"),
        installed: Some((
            ".venv/lib/python3.13/site-packages/glasswork/__init__.py",
            "def NAME():\n    pass\n",
        )),
        ways: &[
            Way("from glasswork import NAME\nuse(NAME)\n", None),
            Way("from glasswork.deep import (\n    other,\n    NAME,\n)\nuse(NAME)\n", None),
            Way("from glasswork import other as NAME\nuse(NAME)\n", None),
            Way("import glasswork\nuse(glasswork.NAME)\n", None),
            Way("from glasswork import Glass\nuse(Glass.NAME)\n", None),
            Way("from app.own import NAME\nuse(NAME)\n", Some("src/app/own.py")),
            Way("from app import NAME\nuse(NAME)\n", Some("src/app/own.py")),
            Way("from ..own import NAME\nuse(NAME)\n", Some("src/app/own.py")),
            Way("from helpers import NAME\nuse(NAME)\n", Some("scripts/helpers.py")),
            Way("from beside import NAME\nuse(NAME)\n", Some("src/app/deep/beside.py")),
            Way("from top import NAME\nuse(NAME)\n", Some("top.py")),
            Way("def other():\n    from glasswork import NAME\n\n\nuse(NAME)\n", Some("src/app/own.py")),
            // A value of a library may hold what the project gave it.
            Way("from glasswork import settings\nuse(settings.NAME)\n", Some("src/app/own.py")),
            Way(
                "try:\n    from glasswork import NAME\nexcept ImportError:\n    from .own import NAME\nuse(NAME)\n",
                Some("src/app/own.py"),
            ),
        ],
    },
    Written {
        ending: "go",
        asks: "deep/ask.go",
        project: &[
            ("go.mod", "module example.com/app\n"),
            ("tools/go.mod", "module example.com/tools\n"),
            ("own/own.go", "package own\n\nfunc NAME() {}\n"),
            ("tools/kit/kit.go", "package kit\n\nfunc NAME() {}\n"),
            ("vendor/example.net/kept/all.go", "package kept\n\nfunc NAME() {}\n"),
        ],
        namesakes: [
            "package other\n\nfunc NAME() {}\n",
            "package other\n\ntype Holder struct {\n\tNAME int\n}\n",
            "package other\n\nfunc (d Doer) NAME() {}\n",
        ],
        again: None,
        installed: None,
        ways: &[
            Way("package deep\n\nimport \"example.org/glasswork\"\n\nvar x = glasswork.NAME()\n", None),
            Way(
                "package deep\n\nimport (\n\t\"errors\"\n\t\"example.com/app/own\"\n)\n\nvar x = errors.NAME()\n",
                None,
            ),
            Way("package deep\n\nimport own \"example.org/glasswork/v2\"\n\nvar x = own.NAME{}\n", None),
            Way("package deep\n\nimport \"example.com/app/own\"\n\nvar x = own.NAME()\n", Some("own/own.go")),
            Way(
                "package deep\n\nimport \"example.com/tools/kit\"\n\nvar x = kit.NAME()\n",
                Some("tools/kit/kit.go"),
            ),
            Way(
                "package deep\n\nimport \"example.net/kept\"\n\nvar x = kept.NAME()\n",
                Some("vendor/example.net/kept/all.go"),
            ),
        ],
    },
    Written {
        ending: "java",
        asks: "src/main/java/com/acme/deep/Ask.java",
        project: &[
            (
                "src/main/java/com/acme/own/Base.java",
                "package com.acme.own;\n\npublic class Base {\n  void NAME() {}\n}\n",
            ),
            ("src/main/java/com/acme/own/NAME.java", "package com.acme.own;\n\npublic class NAME {}\n"),
            (
                "src/main/java/com/acme/own/All.java",
                "package com.acme.own;\n\npublic class All {\n  static class NAME {}\n}\n",
            ),
        ],
        namesakes: [
            "package other;\n\nclass NAME {}\n",
            "package other;\n\nclass Holder {\n  int NAME;\n}\n",
            "package other;\n\nclass Doer {\n  void NAME() {}\n}\n",
        ],
        again: None,
        installed: None,
        ways: &[
            Way(
                "package com.acme.deep;\n\nimport org.glasswork.NAME;\n\nclass Ask { Object x = new NAME(); }\n",
                None,
            ),
            Way(
                "package com.acme.deep;\n\nimport static java.util.Map.NAME;\n\nclass Ask { Object x = new NAME(); }\n",
                None,
            ),
            Way(
                "package com.acme.deep;\n\nimport com.acmeworks.own.NAME;\n\nclass Ask { Object x = new NAME(); }\n",
                None,
            ),
            Way(
                "package com.acme.deep;\n\nimport org.glasswork.Glass;\n\nclass Ask { Object x = Glass.NAME(); }\n",
                None,
            ),
            Way(
                "package com.acme.deep;\n\nimport static org.glasswork.Glass.NAME;\n\nclass Ask { void go() { NAME(); } }\n",
                None,
            ),
            // A member that the class has itself, or from the one it extends, hides an import.
            Way(
                "package com.acme.deep;\n\nimport static org.glasswork.Glass.NAME;\n\nclass Ask {\n  void NAME() {}\n  void go() { NAME(); }\n}\n",
                Some("src/main/java/com/acme/deep/Ask.java"),
            ),
            Way(
                "package com.acme.deep;\n\nimport static org.glasswork.Glass.NAME;\n\nclass Ask extends com.acme.own.Base { void go() { NAME(); } }\n",
                Some("src/main/java/com/acme/own/Base.java"),
            ),
            Way(
                "package com.acme.deep;\n\nimport com.acme.own.NAME;\n\nclass Ask { Object x = new NAME(); }\n",
                Some("src/main/java/com/acme/own/NAME.java"),
            ),
            Way(
                "package com.acme.deep;\n\nimport com.acme.own.All.NAME;\n\nclass Ask { Object x = new NAME(); }\n",
                Some("src/main/java/com/acme/own/All.java"),
            ),
        ],
    },
    Written {
        ending: "kt",
        asks: "src/deep/Ask.kt",
        project: &[
            // The folders leave out what all the packages start with.
            ("src/own/Own.kt", "package com.acme.app.own\n\nfun NAME() {}\n"),
            ("src/own/More.kt", "package com.acme.app.own\n\nfun Glass.NAME() {}\n"),
            ("src/own/Base.kt", "package com.acme.app.own\n\nopen class Base {\n    fun NAME() {}\n}\n"),
            // Another module leaves out more.
            ("money/src/Money.kt", "package com.acme.money\n\nfun NAME() {}\n"),
        ],
        namesakes: [
            "package other\n\nclass NAME\n",
            "package other\n\nclass Holder(\n    val NAME: Int,\n)\n",
            "package other\n\nclass Doer {\n    fun NAME() {}\n}\n",
        ],
        again: None,
        installed: None,
        ways: &[
            Way("package com.acme.app.deep\n\nimport org.glasswork.NAME\n\nval x = NAME()\n", None),
            Way(
                "package com.acme.app.deep\n\nimport com.acme.glasswork.Other as NAME\n\nval x = NAME()\n",
                None,
            ),
            Way(
                "package com.acme.app.deep\n\nimport com.acme.app.own.NAME\n\nval x = NAME()\n",
                Some("src/own/Own.kt"),
            ),
            Way(
                "package com.acme.app.deep\n\nimport com.acme.money.NAME\n\nval x = NAME()\n",
                Some("money/src/Money.kt"),
            ),
            Way(
                "package com.acme.app.deep\n\nimport org.glasswork.NAME\n\nclass Ask {\n    fun NAME() {}\n    fun go() = NAME()\n}\n",
                Some("src/deep/Ask.kt"),
            ),
            Way(
                "package com.acme.app.deep\n\nimport org.glasswork.NAME\n\nclass Ask : Base() {\n    fun go() = NAME()\n}\n",
                Some("src/own/Base.kt"),
            ),
            // The project may add to a library's type.
            Way(
                "package com.acme.app.deep\n\nimport org.glasswork.Glass\n\nval x = Glass.NAME()\n",
                Some("src/own/More.kt"),
            ),
        ],
    },
    Written {
        ending: "rs",
        asks: "crates/app/src/deep.rs",
        project: &[
            (
                "crates/app/Cargo.toml",
                "[package]\nname = \"acme-app\"\n\n[dependencies]\nshort = { path = \"../ui\", package = \"acme-ui\" }\n",
            ),
            ("crates/ui/Cargo.toml", "[package]\nname = \"acme-ui\"\n\n[[bench]]\nname = \"glasswork\"\n"),
            ("crates/ui/src/lib.rs", "pub fn NAME() {}\n"),
            ("crates/app/src/lib.rs", "mod own;\nmod deep;\npub use own::NAME;\n"),
            ("crates/app/src/own.rs", "pub fn NAME() {}\n"),
            ("crates/app/src/deep/child.rs", "pub fn NAME() {}\n"),
        ],
        namesakes: [
            "pub struct NAME;\n",
            "pub struct Holder {\n    pub NAME: u8,\n}\n",
            "impl Doer {\n    fn NAME(&self) {}\n}\n",
        ],
        again: None,
        installed: None,
        ways: &[
            Way("use glasswork::NAME;\n\nfn f() { g(NAME) }\n", None),
            Way("use glasswork::{deep::Other as NAME, more};\n\nfn f() { g(NAME) }\n", None),
            Way("use glasswork::{self, NAME};\n\nfn f() { g(NAME) }\n", None),
            Way("use super::*;\nuse std::fmt::NAME;\n\nfn f() { g(NAME) }\n", None),
            Way("use super::*;\nuse own::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/app/src/own.rs")),
            Way(
                "mod tests {\n    use glasswork::NAME;\n}\n\nfn f() { g(NAME) }\n",
                Some("crates/app/src/own.rs"),
            ),
            Way("use std::fmt;\n\nfn f() { fmt::NAME() }\n", None),
            Way("use glasswork as own;\n\nfn f() { own::NAME() }\n", None),
            Way("use crate::own::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/app/src/own.rs")),
            Way("use crate::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/app/src/own.rs")),
            Way("use crate::own;\nuse own::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/app/src/own.rs")),
            Way("mod child;\nuse child::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/app/src/deep/child.rs")),
            Way("use acme_ui::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/ui/src/lib.rs")),
            Way("use short::NAME;\n\nfn f() { g(NAME) }\n", Some("crates/ui/src/lib.rs")),
            // The project's own trait may add to a library's type.
            Way("use glasswork::Glass;\n\nfn f() { Glass::NAME() }\n", Some("crates/app/src/own.rs")),
        ],
    },
];

/// The files beside the project that declare the name too, `other` one in another language.
fn namesakes(lang: &Written, which: [bool; 4]) -> Vec<(String, &'static str)> {
    let folder = lang.asks.rsplit_once('/').unwrap().0;
    let foreign = if ["ts", "js"].contains(&lang.ending) {
        ("other/all.py", "def NAME():\n    pass\n")
    } else {
        ("other/all.ts", "export function NAME() {}\n")
    };
    // One beside the file that asks, the others far from it.
    let places = [
        format!("{folder}/near0.{}", lang.ending),
        format!("other/far1.{}", lang.ending),
        format!("other/far2.{}", lang.ending),
    ];
    let all = places.into_iter().zip(lang.namesakes).chain([(foreign.0.to_string(), foreign.1)]);
    all.zip(which).filter(|(_, is)| *is).map(|(file, _)| file).collect()
}

/// `truth` is the file of the project that declares it, none where it is a library's.
fn holds(found: &[Declaration], truth: Option<&str>) -> Result<(), TestCaseError> {
    let ours: Vec<&str> = found.iter().filter(|d| d.library.is_none()).map(|d| d.path.as_str()).collect();
    match truth {
        None => prop_assert!(ours.is_empty(), "a library's, and found in {:?}", ours),
        Some(truth) => prop_assert!(ours.contains(&truth), "in {}, and found in {:?}", truth, ours),
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_name_of_a_library_is_not_the_projects(
        lang in 0..LANGUAGES.len(),
        name in 0..NAMES.len(),
        which in any::<[bool; 4]>(),
        installed in any::<bool>(),
        again in any::<bool>(),
        placed in any::<bool>(),
    ) {
        let (lang, name) = (&LANGUAGES[lang], NAMES[name]);
        let (_tmp, work, git) = repo();
        let write = |path: &str, text: &str| {
            tool::write(&work, &path.replace("NAME", name), text.replace("NAME", name))
        };
        write(".gitignore", "node_modules/\n.venv/\n");
        lang.project.iter().for_each(|(path, text)| write(path, text));
        namesakes(lang, which).iter().for_each(|(path, text)| write(path, text));
        if let Some((path, text)) = lang.installed.filter(|_| installed) {
            write(path, text);
        }
        write(lang.asks, "");
        sh(&work, &["add", "-A"]);
        for Way(way, truth) in lang.ways {
            let own = lang.again.filter(|_| again && way.contains("(NAME)")).unwrap_or_default();
            // The declaration goes behind the imports and before the use, which is the last thing said.
            let at = way.find("use(").unwrap_or(0);
            let text = &format!("{}{own}{}", &way[..at], &way[at..]).replace("NAME", name);
            let truth = truth.filter(|_| own.is_empty()).or((!own.is_empty()).then_some(lang.asks));
            let truth = truth.map(|t| t.replace("NAME", name));
            let path = lang.asks;
            write(path, text);
            let index = Index::build(&git).unwrap();
            let (peeked, near) = ask(&git, &index, path, text, name, placed);
            holds(&peeked, truth.as_deref()).map_err(|e| TestCaseError::fail(format!("{path}: {text}{e}")))?;
            if truth.is_none() {
                holds(&near, None).map_err(|e| TestCaseError::fail(format!("near, {path}: {text}{e}")))?;
            }
        }
    }
}

/// What a press on the last `name` of `text` finds, with the index and without. A name on its own may be asked for
/// without saying where: a part of a type can still be it then.
fn ask(
    git: &Git,
    index: &Index,
    path: &str,
    text: &str,
    name: &str,
    placed: bool,
) -> (Vec<Declaration>, Vec<Declaration>) {
    let at = text.rfind(name).unwrap();
    let spot = tool::spot_at(text, at);
    let on = peek::receiver_path(text, at);
    let spot = (placed || on.is_none()).then_some(&spot);
    let peeked = peek::peek(git, index, name, Some(path), on.as_deref(), spot, LINES);
    let near = peek::near(git, path, name, on.as_deref(), spot, LINES);
    (peeked.found, near.found)
}

#[test]
fn the_check_sees_a_namesake() {
    let (_tmp, work, git) = repo();
    std::fs::write(work.join("a.ts"), "export type View = string;\n").unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let bare = peek::peek(&git, &index, "View", None, None, None, LINES).found;
    assert!(holds(&bare, None).is_err());
    assert!(holds(&bare, Some("a.ts")).is_ok());
    assert!(holds(&bare, Some("b.ts")).is_err());
}

/// What is pressed may be a declaration itself, of a name the file imports too.
#[test]
fn a_declaration_is_not_a_librarys() {
    let (_tmp, work, git) = repo();
    let text = "import org.gradle.dsl.apply\n\nclass Room {\n    override fun apply(target: Int) {}\n}\n";
    std::fs::write(work.join("Room.kt"), text).unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let (peeked, near) = ask(&git, &index, "Room.kt", text, "apply", true);
    assert_eq!([peeked.len(), near.len()], [1, 1]);
}

/// What a class builds itself with is no member that another inherits.
#[test]
fn a_constructor_is_not_inherited() {
    let (_tmp, work, git) = repo();
    let text = "package app;\n\nimport org.glasswork.View;\n\n@View\nclass Ask extends Base {}\n";
    std::fs::write(work.join("Ask.java"), text).unwrap();
    std::fs::write(work.join("View.java"), "package own;\n\nclass View {\n  View() {}\n}\n").unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let (peeked, near) = ask(&git, &index, "Ask.java", text, "View", true);
    assert_eq!([peeked.len(), near.len()], [0, 0]);
}
