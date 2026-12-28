//! Law: a name is only ever said to be what it can be where it stands. On a module the file imports it is what
//! that module declares at its top, never a field or a member of an enum; on an enum it is that enum's member first; as
//! the label in a value written out (`Crate{Time: 1}`) it is that type's field or nothing. What it is, if anything
//! declares it, comes first; and no part of a type of another language is named.
//!
//! Source: decided 2026-12-24: a click finds what a good editor finds, so `time.Time`
//! must not find a field called Time.
//! Domain: two modules in each of eight languages, each with any of two names declared at its top, as a field of its type and
//! as a member of its enum, beside a file of another language that declares them all, asked from a
//! file that declares the name at its own top and from one that does not; every name through every
//! module, enum and type.
//! Reference: which of them the text was made with.
//! Production path: `peek::peek`, behind the card, `intel peek` and the phone.
//! Prove it rejects: `the_check_sees_a_field_on_a_module`.

mod oracle;
mod support;

use murdock_core::git::Git;
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{self, LINES, Peeked};
use proptest::prelude::*;
use support::tool::{self, files_of, spot_at};
use support::{repo, sh};

const NAMES: [&str; 2] = ["Time", "Page"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Top,
    Type,
    Enum,
}
use Owner::{Enum, Top, Type};
const OWNERS: [Owner; 3] = [Top, Type, Enum];

/// One of the two modules a project has.
struct Module {
    name: &'static str,
    ty: &'static str,
    en: &'static str,
}
const MODULES: [Module; 2] = [
    Module { name: "stock", ty: "Crate", en: "Colour" },
    Module { name: "depot", ty: "Barrel", en: "Shape" },
];

/// How a language writes each: `None` where it has no such thing. `N` is the name, `T` the type, `E` the enum, `M` the
/// module.
struct Written {
    ending: &'static str,
    /// The module's file, `M` its name.
    file: &'static str,
    head: &'static str,
    top: Option<&'static str>,
    ty: [&'static str; 3],
    en: Option<[&'static str; 3]>,
    /// What the file that uses them starts with, once for each module.
    import: &'static str,
    on_module: Option<&'static str>,
    on_enum: Option<&'static str>,
    label: Option<&'static str>,
}

const LANGUAGES: [Written; 8] = [
    Written {
        ending: "go",
        file: "M/all.go",
        head: "package M\n",
        top: Some("const N = 1"),
        ty: ["type T struct {", "\tN int", "}"],
        en: None,
        import: "\t\"example.com/app/M\"\n",
        on_module: Some("var x = M.N\n"),
        on_enum: None,
        label: Some("var x = M.T{Other: 2, N: 1}\n"),
    },
    Written {
        ending: "ts",
        file: "M.ts",
        head: "",
        top: Some("export const N = 1;"),
        ty: ["export class T {", "  N = 1;", "}"],
        en: Some(["export enum E {", "  N,", "}"]),
        import: "import * as M from './M';\nimport { T, E } from './M';\n",
        on_module: Some("const x = M.N;\n"),
        on_enum: Some("const x = E.N;\n"),
        label: None,
    },
    Written {
        ending: "js",
        file: "M.js",
        head: "",
        top: Some("export const N = 1;"),
        ty: ["export class T {", "  N = 1;", "}"],
        en: Some(["export const E = {", "  N: 1,", "};"]),
        import: "import * as M from './M';\nimport { T, E } from './M';\n",
        on_module: Some("const x = M.N;\n"),
        on_enum: Some("const x = E.N;\n"),
        label: None,
    },
    Written {
        ending: "py",
        file: "M.py",
        head: "",
        top: Some("N = 1"),
        ty: ["class T:", "    N: int = 1", ""],
        en: Some(["class E(Enum):", "    N = 1", ""]),
        import: "import M\nfrom M import T, E\n",
        on_module: Some("x = M.N\n"),
        on_enum: Some("x = E.N\n"),
        label: Some("x = T(Other=2, N=1)\n"),
    },
    Written {
        ending: "rs",
        file: "src/M.rs",
        head: "",
        top: Some("pub const N: u8 = 1;"),
        ty: ["pub struct T {", "    pub N: u8,", "}"],
        en: Some(["pub enum E {", "    N,", "}"]),
        import: "use crate::M::{T, E};\n",
        on_module: None,
        on_enum: Some("fn f() { let x = E::N; }\n"),
        label: Some("fn f() { let x = T { Other: 2, N: 1 }; }\n"),
    },
    Written {
        ending: "java",
        file: "M/M.java",
        head: "package M;\n",
        top: None,
        ty: ["class T {", "  int N;", "}"],
        en: Some(["enum E {", "  N,", "}"]),
        import: "import M.E;\n",
        on_module: None,
        on_enum: Some("class Use { int x = E.N; }\n"),
        label: None,
    },
    Written {
        ending: "kt",
        file: "M/M.kt",
        head: "package M\n",
        top: Some("const val N = 1"),
        ty: ["class T(", "    val N: Int,", ")"],
        en: Some(["enum class E {", "    N,", "}"]),
        import: "import M.T\nimport M.E\n",
        on_module: None,
        on_enum: Some("val x = E.N\n"),
        label: Some("val x = T(Other = 2, N = 1)\n"),
    },
    Written {
        ending: "swift",
        file: "M/M.swift",
        head: "",
        top: Some("let N = 1"),
        ty: ["struct T {", "  var N: Int", "}"],
        en: Some(["enum E {", "  case N", "}"]),
        import: "",
        on_module: None,
        on_enum: Some("let x = E.N\n"),
        label: Some("let x = T(Other: 2, N: 1)\n"),
    },
];

fn fill(text: &str, module: &Module, name: &str) -> String {
    let one = |c: char| match c {
        'M' => module.name.to_string(),
        'T' => module.ty.to_string(),
        'E' => module.en.to_string(),
        'N' => name.to_string(),
        c => c.to_string(),
    };
    // A letter that stands alone is one to fill in.
    let all: Vec<char> = text.chars().collect();
    let alone = |i: usize| {
        let word = |at: Option<usize>| at.and_then(|at| all.get(at)).is_some_and(|c| c.is_alphanumeric());
        !word(i.checked_sub(1)) && !word(Some(i + 1))
    };
    all.iter().enumerate().map(|(i, c)| if alone(i) { one(*c) } else { c.to_string() }).collect()
}

/// Which names a module declares, by who owns them.
type Has = [[bool; 2]; 3];

/// The module's text, and the line each name it declares is on.
fn text(lang: &Written, module: &Module, has: &Has) -> (String, Vec<(Owner, usize, u32)>) {
    let mut lines: Vec<String> = fill(lang.head, module, "").lines().map(str::to_string).collect();
    let mut at = Vec::new();
    for (owner, names) in OWNERS.into_iter().zip(has) {
        let [open, one, close] = match owner {
            Top => ["", lang.top.unwrap_or_default(), ""],
            Type => lang.ty,
            Enum => lang.en.unwrap_or_default(),
        };
        if one.is_empty() {
            continue;
        }
        lines.push(fill(open, module, ""));
        if owner != Top {
            lines.push(fill(one, module, "Other"));
        }
        for (n, name) in NAMES.iter().enumerate().filter(|(n, _)| names[*n]) {
            lines.push(fill(one, module, name));
            at.push((owner, n, lines.len() as u32));
        }
        lines.push(fill(close, module, ""));
    }
    (lines.join("\n") + "\n", at)
}

/// `truth` is where it is declared, if it is; `only` are the lines of the module's file it can be on at all.
fn is_meant(
    answer: &Peeked,
    file: &str,
    truth: Option<u32>,
    only: impl Fn(&str, u32) -> bool,
) -> Result<(), TestCaseError> {
    let found: Vec<(&str, u32)> = answer.found.iter().map(|d| (d.path.as_str(), d.line)).collect();
    if let Some(line) = truth {
        prop_assert_eq!(found.first().copied(), Some((file, line)), "all: {:?}", found);
    }
    for (path, line) in found {
        prop_assert!(only(path, line), "{}:{} cannot be it", path, line);
    }
    Ok(())
}

fn ask(git: &Git, index: &Index, path: &str, text: &str, name: &str) -> Peeked {
    // The use is the last thing the file says.
    let at = text.rfind(name).unwrap();
    let on = peek::receiver_path(text, at);
    peek::peek(git, index, name, Some(path), on.as_deref(), Some(&spot_at(text, at)), LINES)
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn a_name_is_what_it_can_be(lang in 0..LANGUAGES.len(), has in any::<[Has; 2]>(), own in any::<bool>(), block in 0..6u8) {
        let lang = &LANGUAGES[lang];
        let (_tmp, work, git) = repo();
        let write = |path: &str, text: &str| tool::write(&work, path, text);
        write("go.mod", "module example.com/app\n");
        let foreign = if ["ts", "js"].contains(&lang.ending) { "other.py" } else { "other.ts" };
        write(foreign, if foreign.ends_with("py") {
            "class Crate:\n    Time = 1\n    Page = 2\n"
        } else {
            "export class Crate {\n  Time = 1;\n  Page = 2;\n}\nexport enum Colour { Time, Page }\n"
        });
        let mut made = Vec::new();
        for (module, has) in MODULES.iter().zip(&has) {
            let (text, at) = text(lang, module, has);
            let file = fill(lang.file, module, "");
            write(&file, &text);
            made.push((file, at));
        }
        // Either module comes first.
        let order = if block % 2 == 0 { [0, 1] } else { [1, 0] };
        let imports: String = order.iter().map(|m| fill(lang.import, &MODULES[*m], "")).collect();
        // A module's second major version says so at the end of its path.
        let imports = if (lang.ending, block / 2) == ("go", 2) { imports.replace("\"\n", "/v2\"\n") } else { imports };
        let imports = match (lang.ending, block / 2) {
            ("go", 1..) => format!("package main\nimport (\n{imports})\n"),
            ("go", _) => format!("package main\n{}", imports.replace('\t', "import ")),
            _ => imports,
        };
        let mut asks = Vec::new();
        for (m, module) in MODULES.iter().enumerate() {
            for (owner, form) in [(Top, lang.on_module), (Enum, lang.on_enum), (Type, lang.label)] {
                for (n, name) in NAMES.iter().enumerate() {
                    let Some(form) = form else { continue };
                    let top = lang.top.filter(|_| own).map(|top| fill(top, module, name) + "\n").unwrap_or_default();
                    let text = format!("{imports}{top}{}", fill(form, module, name));
                    let path = format!("use{}.{}", asks.len(), lang.ending);
                    let path = if lang.ending == "rs" { format!("src/{path}") } else { path };
                    write(&path, &text);
                    asks.push((path, text, m, owner, n));
                }
            }
        }
        sh(&work, &["add", "-A"]);
        let index = Index::build(&git).unwrap();
        for (asker, text, m, owner, n) in asks {
            let answer = ask(&git, &index, &asker, &text, NAMES[n]);
            let (file, at) = &made[m];
            let truth = at.iter().find(|(o, name, _)| (*o, *name) == (owner, n)).map(|(_, _, line)| *line);
            let of = |path: &str, line: u32| {
                let (_, at) = made.iter().find(|(file, _)| file == path)?;
                at.iter().find(|(_, _, l)| *l == line).map(|(o, _, _)| *o)
            };
            let only = |path: &str, line: u32| match owner {
                // Another file's own of the name may be listed below it: a module can hand on what others declare.
                Top => of(path, line) == Some(Top) || path != asker && path.contains("use"),
                Type => path == file && Some(line) == truth,
                Enum => of(path, line).is_some() || path.contains("use"),
            };
            is_meant(&answer, file, truth, only)
                .map_err(|e| TestCaseError::fail(format!("{asker}: {text}{e}")))?;
        }
    }
}

/// What an import binds may be no module, and what stands before the dot may be no import.
#[test]
fn a_part_of_what_is_no_module_is_found() {
    let (_tmp, work, git) = repo();
    let files = [
        ("user.js", "class User {\n  static findByEmail(e) {}\n}\nmodule.exports = User;\n"),
        ("app.js", "const User = require('./user');\nUser.findByEmail(1);\n"),
        ("client.js", "class Client {\n  sendAll() {}\n}\nmodule.exports = new Client();\n"),
        ("mail.js", "const client = require('./client');\nclient.sendAll();\n"),
        ("jobs.py", "class JobQueue:\n    def put_job(self, x):\n        pass\n"),
        ("work.py", "import queue\n\nclass Work:\n    def run(self):\n        self.queue.put_job(1)\n"),
        (
            "models.py",
            "class UserBase(BaseModel):\n    email: str\n\nclass UserCreate(UserBase):\n    password: str\n",
        ),
        ("add.py", "from models import UserCreate as New\n\nnew = New(password=1, email=2)\n"),
        ("other.py", "class Letter:\n    email: str\n"),
        ("app/models.py", "class Account:\n    pass\n"),
        ("dotted.py", "import app.models\n\nclass Account:\n    pass\n\nnew = app.models.Account()\n"),
    ];
    files_of(&work, &files);
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    for (from, name, want) in [
        ("app.js", "findByEmail", "user.js User.findByEmail"),
        ("mail.js", "sendAll", "client.js Client.sendAll"),
        ("work.py", "put_job", "jobs.py JobQueue.put_job"),
        ("add.py", "password", "models.py UserCreate.password"),
        ("add.py", "email", "models.py UserBase.email"),
        ("dotted.py", "Account", "app/models.py Account"),
    ] {
        let text = files.iter().find(|f| f.0 == from).unwrap().1;
        let found = ask(&git, &index, from, text, name).found;
        let found: Vec<String> = found.iter().map(|d| format!("{} {}", d.path, d.qualified)).collect();
        assert_eq!(found, [want], "{name} in {from}");
    }
}

#[test]
fn the_check_sees_a_field_on_a_module() {
    let (_tmp, work, git) = repo();
    let text = "package main\n\nimport \"time\"\n\ntype Seen struct {\n\tTime int\n}\n";
    std::fs::write(work.join("a.go"), text).unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let bare = peek::peek(&git, &index, "Time", None, None, None, LINES);
    assert_eq!(bare.found.len(), 1);
    assert!(is_meant(&bare, "a.go", None, |_, _| false).is_err());
}
