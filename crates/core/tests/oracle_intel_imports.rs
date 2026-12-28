//! Law: an import binds exactly the names it lists, each under the name the importing file
//! writes it by — an alias, never the name it hides — and a line that does not say what it
//! binds (a wildcard, a line cut short) is said to be unknown, never read as binding nothing
//! (`intel::imports::bindings`).
//!
//! Source: `docs/code-intelligence.md` §12 "What a call is not", 2026-12-15: an import is
//! evidence for the names it binds. `{Screen as Settings}` made every `<Stack.Screen>` in
//! social-app's navigator the changed `Screen`.
//! Domain: TypeScript, Python, Rust, Kotlin and PHP statements built from up to four names, each
//! aliased or not, with a default or namespace import, `type` marks, `pub`/`static` forms and
//! wildcards; and statements long enough that the index cuts them. Held apart: an `export … from`
//! line, Java's and Swift's module imports, and a default import's name in the file it comes
//! from (`default`).
//! Reference: `Statement` holds the bindings it was built from; `render` writes it the way each
//! language does.
//! Production path: `murdock_core::intel::imports::bindings`, which `entrypoints::imported` reads
//! to type a call through an import and `entrypoints::callers` to follow an alias.
//! Prove it rejects: `the_reference_tells_an_alias_from_its_name`.

mod oracle;

use murdock_core::intel::imports::{Binding, bindings};
use proptest::prelude::*;

const NAMES: [&str; 6] = ["Screen", "metrics", "OrderService", "useState", "x1", "List"];
const ALIASES: [&str; 4] = ["Settings", "m", "Orders", "S2"];

#[derive(Debug, Clone)]
enum Lang {
    Ts,
    Py,
    Rs,
    Kt,
    Php,
}

#[derive(Debug, Clone)]
struct Statement {
    lang: Lang,
    /// (name, alias)
    names: Vec<(&'static str, Option<&'static str>)>,
    /// TypeScript: a default import before the braces; `*` makes it a namespace.
    default: Option<(&'static str, bool)>,
    wildcard: bool,
    /// Pad the path so the statement is longer than the index keeps.
    long: bool,
}

impl Statement {
    fn path(&self) -> &'static str {
        match self.lang {
            Lang::Ts => "src/a.tsx",
            Lang::Py => "app/a.py",
            Lang::Rs => "src/a.rs",
            Lang::Kt => "app/A.kt",
            Lang::Php => "src/A.php",
        }
    }

    fn render(&self) -> String {
        let pad = if self.long { "x".repeat(murdock_core::intel::imports::KEPT + 20) } else { String::new() };
        let item = |(n, a): &(&str, Option<&str>), arrow: &str| match a {
            Some(a) => format!("{n}{arrow}{a}"),
            None => n.to_string(),
        };
        let list = |arrow: &str| self.names.iter().map(|n| item(n, arrow)).collect::<Vec<_>>().join(", ");
        match self.lang {
            Lang::Ts => {
                let mut parts = Vec::new();
                if let Some((d, ns)) = self.default {
                    parts.push(if ns { format!("* as {d}") } else { d.to_string() });
                }
                if !self.names.is_empty() || parts.is_empty() {
                    let typed: Vec<String> =
                        self.names
                            .iter()
                            .enumerate()
                            .map(|(i, n)| {
                                if i % 2 == 1 { format!("type {}", item(n, " as ")) } else { item(n, " as ") }
                            })
                            .collect();
                    parts.push(format!("{{{}}}", typed.join(", ")));
                }
                format!("import {} from '#/lib{pad}/mod'", parts.join(", "))
            }
            Lang::Py if self.wildcard => format!("from app.lib{pad} import *"),
            Lang::Py => format!("from app.lib{pad} import {}", list(" as ")),
            Lang::Rs if self.wildcard => format!("use crate::lib{pad}::*;"),
            Lang::Rs => format!("pub(crate) use crate::lib{pad}::{{{}}};", list(" as ")),
            Lang::Kt if self.wildcard => format!("import com.acme{pad}.*"),
            Lang::Kt => {
                format!("import com.acme{pad}.{}", item(&self.names[0], " as "))
            }
            Lang::Php => format!("use App\\Lib{pad}\\{{{}}};", list(" as ")),
        }
    }

    /// What it binds, from how it was built.
    fn expected(&self) -> Option<Vec<Binding>> {
        if self.long || self.wildcard {
            return None;
        }
        let b = |name: &str, local: &str| Binding { name: name.into(), local: local.into() };
        let mut out: Vec<Binding> = match self.lang {
            Lang::Kt => {
                let (n, a) = self.names[0];
                vec![b(n, a.unwrap_or(n))]
            }
            _ => self.names.iter().map(|(n, a)| b(n, a.unwrap_or(n))).collect(),
        };
        if let (Lang::Ts, Some((d, ns))) = (&self.lang, self.default) {
            out.push(b(if ns { "*" } else { "default" }, d));
        }
        out.sort();
        Some(out)
    }
}

fn statement() -> impl Strategy<Value = Statement> {
    let names = prop::collection::vec(
        (prop::sample::select(&NAMES[..]), prop::option::of(prop::sample::select(&ALIASES[..]))),
        1..=4,
    )
    // One name once: a statement that lists a name twice does not compile.
    .prop_map(|mut v| {
        v.sort_by_key(|(n, _)| *n);
        v.dedup_by_key(|(n, _)| *n);
        v
    });
    (
        prop_oneof![Just(Lang::Ts), Just(Lang::Py), Just(Lang::Rs), Just(Lang::Kt), Just(Lang::Php)],
        names,
        prop::option::of((prop::sample::select(&["React", "env", "Api"][..]), any::<bool>())),
        prop::bool::weighted(0.15),
        prop::bool::weighted(0.15),
    )
        .prop_map(|(lang, names, default, wildcard, long)| {
            let ts = matches!(lang, Lang::Ts);
            let default = default.filter(|_| ts);
            // A namespace import stands alone: `import * as ns, {a}` does not parse.
            let names = if default.is_some_and(|(_, ns)| ns) { Vec::new() } else { names };
            // PHP and TypeScript have no wildcard import.
            let wildcard = wildcard && matches!(lang, Lang::Py | Lang::Rs | Lang::Kt);
            Statement { lang, names, default, wildcard, long }
        })
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn an_import_binds_what_it_lists_under_the_names_it_gives(s in statement()) {
        let line = s.render();
        // The index keeps a statement cut where it is (`imports::kept`).
        let kept = murdock_core::intel::imports::kept(&line);
        let got = bindings(s.path(), &kept).map(|mut v| {
            v.sort();
            v
        });
        prop_assert_eq!(got, s.expected(), "{}", line);
    }
}

#[test]
fn the_reference_tells_an_alias_from_its_name() {
    let s = Statement {
        lang: Lang::Ts,
        names: vec![("Screen", Some("Settings"))],
        default: None,
        wildcard: false,
        long: false,
    };
    assert_eq!(s.render(), "import {Screen as Settings} from '#/lib/mod'");
    let want = s.expected().unwrap();
    assert_eq!(want, vec![Binding { name: "Screen".into(), local: "Settings".into() }]);
    let cut = Statement { long: true, ..s };
    assert_eq!(cut.expected(), None);
}
