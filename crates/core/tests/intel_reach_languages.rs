//! One program written in six languages, walked the same way: a `Service` gains
//! `userId`, and the walk must find the handlers that call it and only those.
//!
//! Each repository carries a door pack of its own (`.murdock/frameworks/doors/`) that makes every
//! function named `handle…` a front door, so a language no framework pack covers is walked too.
//!
//! - `Api.handleApi` calls it on a field typed `Service`: reached.
//! - `Sub.handleSub` calls it bare in a class that extends `Service`: reached.
//! - `Loose.handleLoose` calls it on a receiver nothing types: not reached, as no call that only
//!   matches by name is followed.
//! - `Own.handleOwn` calls its own `userId`, `Child.handleInherit` the one `Base` declares:
//!   neither is reached.
//! - `Typed.handleTyped` calls `userId` on a field typed `Other`, which declares it, and
//!   `Lib.handleLib` on a library's `StringBuilder`: neither is reached. `Uses.handleUses` calls
//!   it on a subclass of `Service`: reached. `Gen.handleGen` on a generic's `T`: not reached.

mod support;

use std::collections::BTreeSet;

use murdock_core::intel::entrypoints::{Entrypoints, entrypoints_within};
use murdock_core::intel::{framework, impact::impact, index::Index};
use support::reach::{commits_all, doors_are, reached};
use support::tool::{files_of, write};
use support::{repo, sh};

struct Program<'a> {
    lang: &'static str,
    /// The door pack's query: a function whose name starts with `handle`.
    doors: &'static str,
    before: &'a [(&'a str, &'a str)],
    after: &'a [(&'a str, &'a str)],
    /// Handlers, each `Class.method`.
    want: &'static [&'static str],
}

fn walk(p: &Program) -> Entrypoints {
    let (_tmp, work, git) = repo();
    doors_are(&work, p.lang, p.doors);
    files_of(&work, p.before);
    commits_all(&work);
    files_of(&work, p.after);
    let packs = framework::load(&work);
    assert!(
        packs.applied.iter().any(|a| a.framework.manifest.name == "doors"),
        "{}: {:?}",
        p.lang,
        packs.refused
    );
    reached(&work, &git, &packs)
}

fn check(p: &Program) {
    let e = walk(p);
    let got: BTreeSet<&str> = e.doors.iter().map(|d| d.at.as_str()).collect();
    let want: BTreeSet<&str> = p.want.iter().copied().collect();
    assert_eq!(got, want, "{}: {:#?}", p.lang, e.doors.iter().map(|d| (&d.at, &d.chain)).collect::<Vec<_>>());
}

#[test]
fn java() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/Service.java", "class Service {\n}\n"),
            ("src/Base.java", "class Base {\n    String userId() { return \"b\"; }\n}\n"),
            (
                "src/Own.java",
                "class Own {\n    String userId() { return \"o\"; }\n    String handleOwn() { return userId(); }\n}\n",
            ),
            (
                "src/Child.java",
                "class Child extends Base {\n    String handleInherit() { return userId(); }\n}\n",
            ),
            ("src/Sub.java", "class Sub extends Service {\n    String handleSub() { return userId(); }\n}\n"),
            (
                "src/Api.java",
                "class Api {\n    private Service svc;\n    String handleApi() { return svc.userId(); }\n}\n",
            ),
            ("src/Loose.java", "class Loose {\n    String handleLoose(Object o) { return o.userId(); }\n}\n"),
            // A receiver typed as another class that declares `userId` is that class's.
            ("src/Other.java", "class Other {\n    String userId() { return \"x\"; }\n}\n"),
            (
                "src/Typed.java",
                "class Typed {\n    private Other other;\n    String handleTyped() { return other.userId(); }\n}\n",
            ),
            // A receiver typed as a library's class is not the repository's `Service`.
            (
                "src/Lib.java",
                "class Lib {\n    String handleLib() {\n        StringBuilder b = new StringBuilder();\n        \
                 return b.userId();\n    }\n}\n",
            ),
            // A receiver typed as a subclass of `Service` that does not override it is `Service`'s.
            ("src/SubSvc.java", "class SubSvc extends Service {\n}\n"),
            (
                "src/Uses.java",
                "class Uses {\n    private SubSvc s;\n    String handleUses() { return s.userId(); }\n}\n",
            ),
            // A generic's `T` says nothing of what it is: not reached.
            (
                "src/Gen.java",
                "class Gen<T extends Service> {\n    private T t;\n    String handleGen() { return t.userId(); }\n}\n",
            ),
        ],
        after: &[("src/Service.java", "class Service {\n    String userId() { return \"u\"; }\n}\n")],
        want: &["Api.handleApi", "Sub.handleSub", "Uses.handleUses"],
    });
}

#[test]
fn kotlin() {
    check(&Program {
        lang: "kotlin",
        doors: "(function_declaration (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/Service.kt", "open class Service {\n}\n"),
            ("src/Base.kt", "open class Base {\n    fun userId(): String = \"b\"\n}\n"),
            (
                "src/Own.kt",
                "class Own {\n    fun userId(): String = \"o\"\n    fun handleOwn(): String = userId()\n}\n",
            ),
            ("src/Child.kt", "class Child : Base() {\n    fun handleInherit(): String = userId()\n}\n"),
            ("src/Sub.kt", "class Sub : Service() {\n    fun handleSub(): String = userId()\n}\n"),
            (
                "src/Api.kt",
                "class Api(private val svc: Service) {\n    fun handleApi(): String = svc.userId()\n}\n",
            ),
            ("src/Loose.kt", "class Loose {\n    fun handleLoose(o: Any): String = o.userId()\n}\n"),
            // A scope function makes a bare call another object's: not reached.
            (
                "src/Scoped.kt",
                "class Scoped {\n    fun handleScoped(s: Service): String = with(s) {\n        userId()\n    }\n}\n",
            ),
        ],
        after: &[("src/Service.kt", "open class Service {\n    fun userId(): String = \"u\"\n}\n")],
        want: &["Api.handleApi", "Sub.handleSub"],
    });
}

#[test]
fn swift() {
    check(&Program {
        lang: "swift",
        doors: "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("Sources/Service.swift", "class Service {\n}\n"),
            ("Sources/Base.swift", "class Base {\n    func userId() -> String { \"b\" }\n}\n"),
            (
                "Sources/Own.swift",
                "class Own {\n    func userId() -> String { \"o\" }\n    func handleOwn() -> String { userId() }\n}\n",
            ),
            (
                "Sources/Child.swift",
                "class Child: Base {\n    func handleInherit() -> String { userId() }\n}\n",
            ),
            (
                "Sources/Sub.swift",
                "class Sub: Service {\n    func handleSub() -> String { self.userId() }\n}\n",
            ),
            (
                "Sources/Api.swift",
                // A local over several lines is read in its handler, in the handler's class.
                "class Api {\n    let svc: Service = Service()\n    func handleApi() -> String {\n        \
                 let id = svc\n            .userId()\n        return id\n    }\n}\n",
            ),
            (
                "Sources/Loose.swift",
                "class Loose {\n    func handleLoose(o: AnyObject) -> String { o.userId() }\n}\n",
            ),
        ],
        after: &[("Sources/Service.swift", "class Service {\n    func userId() -> String { \"u\" }\n}\n")],
        want: &["Api.handleApi", "Sub.handleSub"],
    });
}

#[test]
fn rust() {
    // No inheritance: the cases are a field typed `Service`, `self` on a type with its own
    // `user_id`, and a path call on another type.
    check(&Program {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/service.rs", "pub struct Service;\n\nimpl Service {\n}\n"),
            (
                "src/own.rs",
                "pub struct Own;\n\nimpl Own {\n    fn user_id(&self) -> String { \"o\".into() }\n    \
                 pub fn handle_own(&self) -> String { self.user_id() }\n}\n",
            ),
            (
                "src/api.rs",
                "pub struct Api {\n    svc: Service,\n}\n\nimpl Api {\n    \
                 pub fn handle_api(&self) -> String { self.svc.user_id() }\n}\n",
            ),
            ("src/loose.rs", "pub fn handle_loose<T: Named>(o: &T) -> String {\n    o.user_id()\n}\n"),
            // Nothing types the receiver: an import of the module the method is in is not enough.
            (
                "src/used.rs",
                "use crate::service::Service;\n\npub fn handle_used(o: &dyn Named) -> String {\n    o.user_id()\n}\n",
            ),
            (
                "src/other.rs",
                "pub struct Other;\n\nimpl Other {\n    fn user_id() -> String { \"x\".into() }\n    \
                 pub fn handle_other() -> String { Self::user_id() }\n}\n",
            ),
        ],
        after: &[(
            "src/service.rs",
            "pub struct Service;\n\nimpl Service {\n    pub fn user_id(&self) -> String { \"u\".into() }\n}\n",
        )],
        want: &["Api.handle_api"],
    });
}

/// The doors a Rust repository reaches when `path` is edited from one text to another.
fn rust_reaches(files: &'static [(&str, &str)], path: &str, from: &str, to: &str) -> Vec<String> {
    let text = files.iter().find(|(p, _)| *p == path).unwrap().1;
    assert!(text.contains(from));
    let after = leak(vec![(path.to_string(), text.replacen(from, to, 1))]);
    let doors = "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n";
    let e = walk(&Program { lang: "rust", doors, before: files, after, want: &[] });
    let mut at: Vec<String> = e.doors.iter().map(|d| d.at.clone()).collect();
    at.sort();
    at
}

/// What only a test build has is no way in: a handler or a test in it is no door, and a chain does
/// not go through what it declares. `#[cfg(not(test))]` and another feature are the program's own.
#[test]
fn rust_test_code_is_no_way_in() {
    const FILES: &[(&str, &str)] = &[
        ("src/load.rs", "pub fn load() -> u8 {\n    1\n}\n"),
        (
            "src/api.rs",
            "use crate::load::load;\n\npub fn handle_live() -> u8 {\n    load()\n}\n\n\
             #[cfg(not(test))]\npub fn handle_built() -> u8 {\n    load()\n}\n\n\
             #[cfg(any(test, feature = \"x\"))]\npub fn handle_feature() -> u8 {\n    load()\n}\n\n\
             #[cfg(test)]\npub fn handle_helper() -> u8 {\n    load()\n}\n\n\
             #[cfg(all(unix, test))]\n#[allow(dead_code)]\npub mod fakes {\n    use super::*;\n\n    \
             pub fn held() -> u8 {\n        load()\n    }\n}\n\n\
             pub fn handle_through() -> u8 {\n    fakes::held()\n}\n\n\
             #[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn handle_test() {\n        \
             assert_eq!(load(), 1);\n    }\n}\n",
        ),
        ("src/lone.rs", "#[tokio::test]\n#[should_panic]\nfn handle_lone() {\n    crate::load::load();\n}\n"),
        // A module of its own file is what its `mod` line says, and so is one below it.
        ("src/main.rs", "mod api;\nmod load;\nmod lone;\n#[cfg(test)]\n// Kept apart.\nmod kept;\n"),
        ("src/kept.rs", "mod below;\n\npub fn handle_kept() -> u8 {\n    crate::load::load()\n}\n"),
        ("src/kept/below.rs", "pub fn handle_below() -> u8 {\n    crate::load::load()\n}\n"),
    ];
    assert_eq!(
        rust_reaches(FILES, "src/load.rs", "1", "2"),
        ["handle_built", "handle_feature", "handle_live"]
    );
    // Nor does an edit in a test start a walk.
    assert_eq!(rust_reaches(FILES, "src/api.rs", "assert_eq!(load(), 1)", "assert!(load() == 1)"), [""; 0]);
}

/// A line taken out of a function counts from the old top, where the tests below may stand by now.
#[test]
fn rust_a_line_taken_away_is_not_in_the_tests_that_moved_up() {
    const FILES: &[(&str, &str)] = &[
        ("src/door.rs", "use crate::api::save;\n\npub fn handle_save() {\n    save()\n}\n"),
        (
            "src/api.rs",
            "fn gone() {}\n\n\n\n\n\nfn save() {\n    let a = 1;\n    let b = 2;\n}\n\n\
         #[cfg(test)]\nmod tests {\n    fn a() {}\n    fn b() {}\n    fn c() {}\n}\n",
        ),
    ];
    let to = "fn save() {\n    let b = 2;\n}";
    let from = "fn gone() {}\n\n\n\n\n\nfn save() {\n    let a = 1;\n    let b = 2;\n}";
    assert_eq!(rust_reaches(FILES, "src/api.rs", from, to), ["handle_save"]);
}

/// `let comments = host.comments()` binds a local and calls a method: neither is the function
/// `comments`, which `let comments = comments()` does call.
#[test]
fn rust_a_local_named_after_a_function_is_no_call_of_it() {
    const FILES: &[(&str, &str)] = &[
        ("src/say.rs", "pub fn comments() -> u8 {\n    1\n}\n"),
        (
            "src/api.rs",
            "use crate::say::comments;\n\npub fn handle_local(host: Host) -> u8 {\n    \
             let comments = host.comments();\n    comments\n}\n\npub fn handle_call() -> u8 {\n    \
             let comments = comments();\n    comments\n}\n",
        ),
    ];
    assert_eq!(rust_reaches(FILES, "src/say.rs", "1", "2"), ["handle_call"]);
}

/// `Vec::new()` in a file that makes a `ReadAt` is not `ReadAt::new`.
#[test]
fn rust_a_path_call_is_the_type_it_names() {
    const FILES: &[(&str, &str)] = &[
        (
            "src/at.rs",
            "pub struct ReadAt {\n    pub n: u8,\n}\n\nimpl ReadAt {\n    pub fn new() -> Self {\n        \
             ReadAt { n: 1 }\n    }\n}\n",
        ),
        (
            "src/api.rs",
            "use crate::at::ReadAt;\n\nfn made() -> ReadAt {\n    ReadAt { n: 3 }\n}\n\n\
             pub fn handle_list() -> Vec<u8> {\n    let all = Vec::new();\n    all\n}\n\n\
             pub fn handle_read() -> u8 {\n    let at = ReadAt::new();\n    at.n\n}\n",
        ),
    ];
    assert_eq!(rust_reaches(FILES, "src/at.rs", "n: 1 }", "n: 2 }"), ["handle_read"]);
}

/// A path that starts with another crate's name is no file of this one with the same name, though
/// `crate::session` may be another crate's module taken in under that name.
#[test]
fn rust_a_path_says_which_crate_it_is_in() {
    const FILES: &[(&str, &str)] = &[
        ("crates/base/src/stack.rs", "pub fn run() -> u8 {\n    1\n}\n"),
        ("crates/base/src/session/connect.rs", "pub fn connect() -> u8 {\n    1\n}\n"),
        ("crates/base/src/session/mod.rs", "mod connect;\npub use connect::connect;\n"),
        ("crates/app/src/main.rs", "mod cli;\nmod window;\nmod group;\nmod own;\npub use base::session;\n"),
        (
            "crates/app/src/group.rs",
            "use base::{session, stack};\n\npub fn handle_group() -> u8 {\n    stack::run()\n}\n",
        ),
        // The package may be called something else than its folder.
        (
            "crates/app/src/own.rs",
            "use shop::cli::stack;\n\npub fn handle_own() -> u8 {\n    stack::run()\n}\n",
        ),
        (
            "crates/app/src/cli/stack.rs",
            "use crate::session::connect;\n\npub fn run() -> u8 {\n    2\n}\n\npub fn handle_connect() -> u8 {\n    \
             connect()\n}\n",
        ),
        (
            "crates/app/src/cli/mod.rs",
            "mod stack;\nuse crate::cli::stack;\n\npub fn handle_cli() -> u8 {\n    stack::run()\n}\n",
        ),
        (
            "crates/app/src/window.rs",
            "use base::stack;\n\npub fn handle_window() -> u8 {\n    stack::run()\n}\n",
        ),
    ];
    assert_eq!(rust_reaches(FILES, "crates/app/src/cli/stack.rs", "2", "3"), ["handle_cli", "handle_own"]);
    assert_eq!(rust_reaches(FILES, "crates/base/src/stack.rs", "1", "3"), ["handle_group", "handle_window"]);
    assert_eq!(rust_reaches(FILES, "crates/base/src/session/connect.rs", "1", "3"), ["handle_connect"]);
}

const TS_DOORS: &str =
    "(method_definition name: (property_identifier) @name (#match? @name \"^handle\")) @door.route\n";

#[test]
fn typescript() {
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/service.ts", "export class Service {\n}\n"),
            ("src/base.ts", "export class Base {\n  userId(): string { return 'b'; }\n}\n"),
            (
                "src/own.ts",
                "export class Own {\n  userId(): string { return 'o'; }\n  handleOwn(): string { return this.userId(); }\n}\n",
            ),
            (
                "src/child.ts",
                "import { Base } from './base';\n\nexport class Child extends Base {\n  \
                 handleInherit(): string { return this.userId(); }\n}\n",
            ),
            (
                "src/sub.ts",
                "import { Service } from './service';\n\nexport class Sub extends Service {\n  \
                 handleSub(): string { return this.userId(); }\n}\n",
            ),
            (
                "src/api.ts",
                "import { Service } from './service';\n\nexport class Api {\n  private svc: Service;\n  \
                 handleApi(): string { return this.svc.userId(); }\n}\n",
            ),
            (
                "src/loose.ts",
                "export class Loose {\n  handleLoose(o: any): string { return o?.userId(); }\n}\n",
            ),
        ],
        after: &[("src/service.ts", "export class Service {\n  userId(): string { return 'u'; }\n}\n")],
        want: &["Api.handleApi", "Sub.handleSub"],
    });
}

#[test]
fn javascript() {
    check(&Program {
        lang: "javascript",
        doors: TS_DOORS,
        before: &[
            ("src/service.js", "export class Service {\n}\n"),
            ("src/base.js", "export class Base {\n  userId() { return 'b'; }\n}\n"),
            (
                "src/own.js",
                "export class Own {\n  userId() { return 'o'; }\n  handleOwn() { return this.userId(); }\n}\n",
            ),
            (
                "src/child.js",
                "import { Base } from './base';\n\nexport class Child extends Base {\n  \
                 handleInherit() { return this.userId(); }\n}\n",
            ),
            (
                "src/sub.js",
                "import { Service } from './service';\n\nexport class Sub extends Service {\n  \
                 handleSub() { return this.userId(); }\n}\n",
            ),
            ("src/loose.js", "export class Loose {\n  handleLoose(o) { return o.userId(); }\n}\n"),
        ],
        after: &[("src/service.js", "export class Service {\n  userId() { return 'u'; }\n}\n")],
        want: &["Sub.handleSub"],
    });
}

/// CommonJS's `require` is an import like ES's: a handler that requires the changed function,
/// by name or as the module, is reached as one that imports it is. One that names it with no
/// import, in another folder, is not.
#[test]
fn javascript_commonjs() {
    check(&Program {
        lang: "javascript",
        doors: TS_DOORS,
        before: &[
            ("src/total.js", "function total(id) {\n  return 1;\n}\n\nmodule.exports = { total };\n"),
            (
                "src/esm.js",
                "import { total } from './total';\n\nexport class Esm {\n  handleEsm(id) { return total(id); }\n}\n",
            ),
            (
                "src/cjs.js",
                "const { total } = require('./total');\n\nclass Cjs {\n  handleCjs(id) { return total(id); }\n}\n",
            ),
            (
                "src/named.js",
                "const api = require('./total');\n\nclass Named {\n  handleNamed(id) { return api.total(id); }\n}\n",
            ),
            ("lib/loose.js", "class Loose {\n  handleLoose(id) { return total(id); }\n}\n"),
        ],
        after: &[("src/total.js", "function total(id) {\n  return 2;\n}\n\nmodule.exports = { total };\n")],
        want: &["Esm.handleEsm", "Cjs.handleCjs", "Named.handleNamed"],
    });
}

/// A response that gains a field, its base that gains one, and a type the response's method
/// only makes a local of, which changes too: the handler's contract is the response and its
/// base, never the local's type.
struct Contract {
    lang: &'static str,
    doors: &'static str,
    before: &'static [(&'static str, &'static str)],
    after: &'static [(&'static str, &'static str)],
    handler: &'static str,
    /// (type, through, extends)
    want: &'static [(&'static str, Option<&'static str>, bool)],
}

fn contract(c: &Contract) {
    let e = walk(&Program { lang: c.lang, doors: c.doors, before: c.before, after: c.after, want: &[] });
    let door = e.doors.iter().find(|d| d.at == c.handler).unwrap_or_else(|| {
        panic!(
            "{}: {} not reached: {:?}",
            c.lang,
            c.handler,
            e.doors.iter().map(|d| &d.at).collect::<Vec<_>>()
        )
    });
    let mut got: Vec<(&str, Option<&str>, bool)> =
        door.contract.iter().map(|k| (k.ty.as_str(), k.via.as_deref(), k.extends)).collect();
    got.sort();
    let mut want = c.want.to_vec();
    want.sort();
    assert_eq!(got, want, "{}", c.lang);
    assert!(door.intended, "{}: a handler whose response changed is intended", c.lang);
}

#[test]
fn kotlin_contract() {
    contract(&Contract {
        lang: "kotlin",
        doors: "(function_declaration (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/Pricing.kt", "class Pricing {\n}\n"),
            ("src/Base.kt", "open class Base {\n}\n"),
            (
                "src/Response.kt",
                "class Response(val id: String) : Base() {\n    fun total(): Int {\n        \
                 val p: Pricing = Pricing()\n        return 0\n    }\n}\n",
            ),
            ("src/Api.kt", "class Api {\n    fun handleGet(): Response = Response(\"x\")\n}\n"),
        ],
        after: &[
            ("src/Pricing.kt", "class Pricing {\n    val rate: Int = 1\n}\n"),
            ("src/Base.kt", "open class Base {\n    val trace: String = \"\"\n}\n"),
            (
                "src/Response.kt",
                "class Response(val id: String) : Base() {\n    val kind: String = \"\"\n\n    fun total(): Int {\n        \
                 val p: Pricing = Pricing()\n        return 0\n    }\n}\n",
            ),
        ],
        handler: "Api.handleGet",
        want: &[("Response", None, false), ("Base", Some("Response"), true)],
    });
}

#[test]
fn swift_contract() {
    contract(&Contract {
        lang: "swift",
        doors: "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("Sources/Pricing.swift", "class Pricing {\n}\n"),
            ("Sources/Base.swift", "class Base {\n}\n"),
            (
                "Sources/Response.swift",
                "class Response: Base {\n    var id = \"\"\n    func total() -> Int {\n        \
                 let p: Pricing = Pricing()\n        return 0\n    }\n}\n",
            ),
            ("Sources/Api.swift", "class Api {\n    func handleGet() -> Response { Response() }\n}\n"),
        ],
        after: &[
            ("Sources/Pricing.swift", "class Pricing {\n    var rate = 1\n}\n"),
            ("Sources/Base.swift", "class Base {\n    var trace = \"\"\n}\n"),
            (
                "Sources/Response.swift",
                "class Response: Base {\n    var id = \"\"\n    var kind = \"\"\n    func total() -> Int {\n        \
                 let p: Pricing = Pricing()\n        return 0\n    }\n}\n",
            ),
        ],
        handler: "Api.handleGet",
        want: &[("Response", None, false), ("Base", Some("Response"), true)],
    });
}

#[test]
fn rust_contract() {
    contract(&Contract {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/pricing.rs", "pub struct Pricing {\n}\n"),
            (
                "src/response.rs",
                "use crate::pricing::Pricing;\n\npub struct Response {\n    pub id: String,\n}\n\nimpl Response {\n    pub fn total(&self) -> i32 {\n        \
                 let p: Pricing = Pricing {};\n        0\n    }\n}\n",
            ),
            (
                "src/api.rs",
                "use crate::response::Response;\n\npub fn handle_get() -> Response {\n    todo!()\n}\n",
            ),
        ],
        after: &[
            ("src/pricing.rs", "pub struct Pricing {\n    pub rate: i32,\n}\n"),
            (
                "src/response.rs",
                "use crate::pricing::Pricing;\n\npub struct Response {\n    pub id: String,\n    pub kind: String,\n}\n\nimpl Response {\n    \
                 pub fn total(&self) -> i32 {\n        let p: Pricing = Pricing {};\n        0\n    }\n}\n",
            ),
        ],
        handler: "handle_get",
        want: &[("Response", None, false)],
    });
}

#[test]
fn typescript_contract() {
    contract(&Contract {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/pricing.ts", "export class Pricing {\n}\n"),
            ("src/base.ts", "export class Base {\n}\n"),
            (
                "src/response.ts",
                "import { Base } from './base';\nimport { Pricing } from './pricing';\n\n\
                 export class Response extends Base {\n  id = '';\n\n  total(): number {\n    \
                 const p: Pricing = new Pricing();\n    return 0;\n  }\n}\n",
            ),
            (
                "src/api.ts",
                "import { Response } from './response';\n\nexport class Api {\n  handleGet(): Response {\n    \
                 return new Response();\n  }\n}\n",
            ),
        ],
        after: &[
            ("src/pricing.ts", "export class Pricing {\n  rate = 1;\n}\n"),
            ("src/base.ts", "export class Base {\n  trace = '';\n}\n"),
            (
                "src/response.ts",
                "import { Base } from './base';\nimport { Pricing } from './pricing';\n\n\
                 export class Response extends Base {\n  id = '';\n  kind = '';\n\n  total(): number {\n    \
                 const p: Pricing = new Pricing();\n    return 0;\n  }\n}\n",
            ),
        ],
        handler: "Api.handleGet",
        want: &[("Response", None, false), ("Base", Some("Response"), true)],
    });
}

/// An interface is only ever named as a type: a decorator call that shares its name
/// (`@Query()` beside a changed `interface Query`) reaches nothing, and is no contract.
#[test]
fn typescript_interface() {
    let p = Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/query.ts", "export interface Query {\n  page: number;\n}\n"),
            ("src/filter.ts", "export interface Filter {\n  text: string;\n}\n"),
            (
                "src/api.ts",
                "import { Filter } from './filter';\n\nexport class Api {\n  \
                 handleList(@Query() q: Filter): string {\n    return q.text;\n  }\n\n  \
                 handleOther(@Query() q: string): string {\n    return q;\n  }\n}\n",
            ),
        ],
        after: &[
            ("src/query.ts", "export interface Query {\n  page: number;\n  size: number;\n}\n"),
            ("src/filter.ts", "export interface Filter {\n  text: string;\n  tag?: string;\n}\n"),
        ],
        want: &[],
    };
    let e = walk(&p);
    let at: Vec<&str> = e.doors.iter().map(|d| d.at.as_str()).collect();
    assert_eq!(at, vec!["Api.handleList"], "{:#?}", e.doors);
    let contract: Vec<&str> = e.doors[0].contract.iter().map(|c| c.ty.as_str()).collect();
    assert_eq!(contract, vec!["Filter"]);
}

/// A type only written as a type travels through the signatures that carry it, not through
/// every caller of a function that names it: a union that gains a channel reaches the handler
/// whose parameter is that union, not every handler that registers a channel.
#[test]
fn typescript_registry_type() {
    let p = Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/channels.ts", "export type Channel = 'a' | 'b';\n"),
            (
                "src/register.ts",
                "import { Channel } from './channels';\n\nexport function register(ch: Channel): string {\n  return ch;\n}\n",
            ),
            (
                "src/api.ts",
                "import { register } from './register';\nimport { Channel } from './channels';\n\n\
                 export class Api {\n  handleA(): string {\n    return register('a');\n  }\n\n  \
                 handleTyped(ch: Channel): string {\n    return register(ch);\n  }\n}\n",
            ),
        ],
        after: &[("src/channels.ts", "export type Channel = 'a' | 'b' | 'c';\n")],
        want: &[],
    };
    let e = walk(&p);
    let at: Vec<&str> = e.doors.iter().map(|d| d.at.as_str()).collect();
    assert_eq!(at, vec!["Api.handleTyped"], "{:#?}", e.doors);
}

/// A type that is constructed runs where it is made: a view that gains state reaches the screen
/// that renders the view that renders it, though no signature on the way names it.
#[test]
fn swift_rendered_view() {
    let p = Program {
        lang: "swift",
        doors: "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            (
                "Sources/Badge.swift",
                "struct Badge: View {\n    var body: some View {\n        Text(\"b\")\n    }\n}\n",
            ),
            (
                "Sources/Card.swift",
                "struct Card: View {\n    var body: some View {\n        Badge()\n    }\n}\n",
            ),
            (
                "Sources/Router.swift",
                "class Router {\n    func handleCard() -> some View {\n        Card()\n    }\n}\n",
            ),
        ],
        after: &[(
            "Sources/Badge.swift",
            "struct Badge: View {\n    @State var on = false\n    var body: some View {\n        Text(\"b\")\n    }\n}\n",
        )],
        want: &[],
    };
    let e = walk(&p);
    let at: Vec<&str> = e.doors.iter().map(|d| d.at.as_str()).collect();
    assert_eq!(at, vec!["Router.handleCard"], "{:#?}", e.doors);
}

const SWIFT_DOORS: &str =
    "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n";

/// A field is its own view's: another view that shares the protocol and writes the name means
/// its own.
#[test]
fn swift_field_of_another_view() {
    check(&Program {
        lang: "swift",
        doors: SWIFT_DOORS,
        before: &[
            (
                "Sources/Detail.swift",
                "struct Detail: View {\n    var body: some View {\n        Text(\"d\")\n    }\n}\n",
            ),
            (
                "Sources/Overlay.swift",
                "struct Overlay: View {\n    var isLoading = false\n    var body: some View {\n        \
                 if !isLoading { Text(\"o\") }\n    }\n}\n",
            ),
            (
                "Sources/Router.swift",
                "class Router {\n    func handleDetail() -> some View {\n        Detail()\n    }\n    \
                 func handleOverlay() -> some View {\n        Overlay()\n    }\n}\n",
            ),
        ],
        after: &[(
            "Sources/Detail.swift",
            "struct Detail: View {\n    @State private var isLoading: Bool = true\n    var body: some View {\n        \
             if !isLoading { Text(\"d\") }\n    }\n}\n",
        )],
        want: &["Router.handleDetail"],
    });
}

/// A property's type is what it starts as when nothing is written after its name.
#[test]
fn swift_property_typed_by_its_starting_value() {
    check(&Program {
        lang: "swift",
        doors: SWIFT_DOORS,
        before: &[
            (
                "Sources/Client.swift",
                "class InstanceClient {\n    func fetch() -> Int {\n        return 1\n    }\n}\n",
            ),
            ("Sources/Other.swift", "class Other {\n    func fetch() -> Int {\n        return 1\n    }\n}\n"),
            (
                "Sources/Login.swift",
                "class Login {\n    private var client = InstanceClient()\n    private var other = Other()\n    \
                 func handleLogin() -> Int {\n        return client.fetch()\n    }\n    \
                 func handleOther() -> Int {\n        return other.fetch()\n    }\n}\n",
            ),
        ],
        after: &[(
            "Sources/Client.swift",
            "class InstanceClient {\n    func fetch() -> Int {\n        return 2\n    }\n}\n",
        )],
        want: &["Login.handleLogin"],
    });
}

/// Six views deep: from a view's `body` to the view is no call, so the screen is within reach.
#[test]
fn swift_views_nested_deep() {
    let mut before: Vec<(String, String)> = (1..=5)
        .map(|n| {
            (
                format!("Sources/V{n}.swift"),
                format!(
                    "struct V{n}: View {{\n    var body: some View {{\n        V{}()\n    }}\n}}\n",
                    n + 1
                ),
            )
        })
        .collect();
    before.push((
        "Sources/V6.swift".into(),
        "struct V6: View {\n    var body: some View {\n        Text(\"a\")\n    }\n}\n".into(),
    ));
    before.push((
        "Sources/Router.swift".into(),
        "class Router {\n    func handleScreen() -> some View {\n        V1()\n    }\n}\n".into(),
    ));
    let after = vec![(
        "Sources/V6.swift".to_string(),
        "struct V6: View {\n    var body: some View {\n        Text(\"b\")\n    }\n}\n".to_string(),
    )];
    check(&Program {
        lang: "swift",
        doors: SWIFT_DOORS,
        before: leak(before),
        after: leak(after),
        want: &["Router.handleScreen"],
    });
}

/// A case added under another in a router's switch is its own screen: the grammar ends a case
/// where the next begins, and the changed line is the later one's.
#[test]
fn swift_case_added_under_another() {
    let router = |extra: &str| {
        format!(
            "import SwiftUI\n\nextension View {{\n  func withAppRouter() -> some View {{\n    \
             navigationDestination(for: RouterDestination.self) {{ destination in\n      switch destination {{\n      \
             case .list(let list):\n        TimelineView(\n          list: list)\n{extra}      case .settings:\n        \
             SettingsView()\n      }}\n    }}\n  }}\n}}\n"
        )
    };
    let (_tmp, work, git) = repo();
    doors_are(&work, "swift", include_str!("../../../frameworks/swiftui-navigation/swift.scm"));
    write(&work, "App/Router.swift", router(""));
    commits_all(&work);
    write(&work, "App/Router.swift", router("      case .collection(let c):\n        CollectionView(c)\n"));
    let e = reached(&work, &git, &framework::load(&work));
    let got: Vec<&str> = e.doors.iter().map(|d| d.label.as_str()).collect();
    assert_eq!(got, vec!["screen collection"], "{:#?}", e.doors);
}

/// A declaration reached first for a type it only carries, and then by a way where the type's
/// code runs, is walked on as the second: `run` passes `Point` on to `helper` and also makes one
/// with `build`, so the handler that calls `run` is reached.
#[test]
fn typescript_carried_then_run() {
    let p = Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/point.ts", "export class Point {\n  x = 0;\n}\n"),
            (
                "src/util.ts",
                "import { Point } from './point';\n\nexport function helper(p: Point): number {\n  return p.x;\n}\n\n\
                 export function build(): number {\n  return new Point().x;\n}\n\n\
                 export function run(p: Point): number {\n  return helper(p) + build();\n}\n",
            ),
            (
                "src/api.ts",
                "import { run } from './util';\n\nexport class Api {\n  handleGo(): number {\n    return run(null);\n  }\n}\n",
            ),
        ],
        after: &[("src/point.ts", "export class Point {\n  x = 0;\n  y = 0;\n}\n")],
        want: &[],
    };
    let e = walk(&p);
    let at: Vec<&str> = e.doors.iter().map(|d| d.at.as_str()).collect();
    assert_eq!(at, vec!["Api.handleGo"], "{:#?}", e.doors);
}

/// A typed way takes a declaration over from a name match that claimed it first: a new
/// interface method that shares the edited method's name finds the handler before the edited
/// implementation's own typed path does, and the handler is still a door.
#[test]
fn java_typed_way_takes_over() {
    let p = Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/a/Resolver.java", "interface Resolver {\n}\n"),
            ("src/b/Loans.java", "interface Loans {\n    long resolve(String id);\n}\n"),
            (
                "src/b/LoansImpl.java",
                "class LoansImpl implements Loans {\n    public long resolve(String id) {\n        return 1;\n    }\n}\n",
            ),
            (
                "src/c/Api.java",
                "class Api {\n    private Loans loans;\n    long handleGet(String id) { return loans.resolve(id); }\n}\n",
            ),
        ],
        after: &[
            ("src/a/Resolver.java", "interface Resolver {\n    long resolve(String id);\n}\n"),
            (
                "src/b/LoansImpl.java",
                "class LoansImpl implements Loans {\n    public long resolve(String id) {\n        return 2;\n    }\n}\n",
            ),
        ],
        want: &["Api.handleGet"],
    };
    check(&p);
}

/// A receiver typed as a base two levels up is one of the walked method's own: `Impl` implements
/// `Mid`, which extends `Top`, and a call on a field typed `Top` reaches `Impl.userId`.
#[test]
fn java_base_of_a_base() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/Top.java", "interface Top {\n    String userId();\n}\n"),
            ("src/Mid.java", "interface Mid extends Top {\n}\n"),
            (
                "src/Impl.java",
                "class Impl implements Mid {\n    public String userId() {\n        return \"a\";\n    }\n}\n",
            ),
            (
                "src/Api.java",
                "class Api {\n    private Top top;\n    String handleTop() { return top.userId(); }\n}\n",
            ),
        ],
        after: &[(
            "src/Impl.java",
            "class Impl implements Mid {\n    public String userId() {\n        return \"b\";\n    }\n}\n",
        )],
        want: &["Api.handleTop"],
    });
}

/// Two types of one name in two modules: the handler's contract is read from the one its file
/// imports, not from every `Response` in the repository.
#[test]
fn typescript_contract_of_the_imported_type() {
    let p = Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/pricing.ts", "export class Pricing {\n}\n"),
            (
                "src/a/response.ts",
                "import { Pricing } from '../pricing';\n\nexport class Response {\n  pricing: Pricing;\n}\n",
            ),
            ("src/b/response.ts", "export class Response {\n  id = '';\n}\n"),
            (
                "src/api.ts",
                "import { Response } from './b/response';\nimport { Pricing } from './pricing';\n\n\
                 export class Api {\n  handleGet(): Response {\n    return new Response();\n  }\n\n  \
                 handlePrice(p: Pricing): string {\n    return '';\n  }\n}\n",
            ),
        ],
        after: &[
            ("src/pricing.ts", "export class Pricing {\n  rate = 1;\n}\n"),
            // The handler is edited too, so it is reached and its contract read.
            (
                "src/api.ts",
                "import { Response } from './b/response';\nimport { Pricing } from './pricing';\n\n\
                 export class Api {\n  handleGet(): Response {\n    const r = new Response();\n    return r;\n  }\n\n  \
                 handlePrice(p: Pricing): string {\n    return '';\n  }\n}\n",
            ),
        ],
        want: &[],
    };
    let e = walk(&p);
    assert!(e.doors.iter().any(|d| d.at == "Api.handleGet"), "{:#?}", e.doors);
    for d in &e.doors {
        let c: Vec<&str> = d.contract.iter().map(|c| c.ty.as_str()).collect();
        match d.at.as_str() {
            "Api.handlePrice" => assert_eq!(c, vec!["Pricing"]),
            other => assert!(c.is_empty(), "{other}: {c:?}"),
        }
    }
    assert!(e.doors.iter().any(|d| d.at == "Api.handlePrice"), "{:#?}", e.doors);
}

/// A name dozens of declarations share is not followed on the name alone: with ten other
/// `create`s, an untyped `o.create()` is not the changed `Service.create`; a call on a field
/// typed `Service` still is.
#[test]
fn typescript_crowded_name() {
    let mut before: Vec<(&'static str, &'static str)> = vec![
        ("src/service.ts", "export class Service {\n  create(): string {\n    return 'a';\n  }\n}\n"),
        (
            "src/api.ts",
            "import { Service } from './service';\n\nexport class Api {\n  private svc: Service;\n  \
             handleTyped(): string {\n    return this.svc.create();\n  }\n\n  \
             handleGuess(o: any): string {\n    return o.create();\n  }\n}\n",
        ),
    ];
    const OTHERS: [(&str, &str); 10] = [
        ("src/o0.ts", "export class O0 {\n  create() {}\n}\n"),
        ("src/o1.ts", "export class O1 {\n  create() {}\n}\n"),
        ("src/o2.ts", "export class O2 {\n  create() {}\n}\n"),
        ("src/o3.ts", "export class O3 {\n  create() {}\n}\n"),
        ("src/o4.ts", "export class O4 {\n  create() {}\n}\n"),
        ("src/o5.ts", "export class O5 {\n  create() {}\n}\n"),
        ("src/o6.ts", "export class O6 {\n  create() {}\n}\n"),
        ("src/o7.ts", "export class O7 {\n  create() {}\n}\n"),
        ("src/o8.ts", "export class O8 {\n  create() {}\n}\n"),
        ("src/o9.ts", "export class O9 {\n  create() {}\n}\n"),
    ];
    before.extend(OTHERS);
    let before: &'static [(&'static str, &'static str)] = Box::leak(before.into_boxed_slice());
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before,
        after: &[(
            "src/service.ts",
            "export class Service {\n  create(): string {\n    return 'b';\n  }\n}\n",
        )],
        want: &["Api.handleTyped"],
    });
}

/// A type that changes reaches the type that holds it in a field, one field down as a handler's
/// contract reads: `RoleDTO` holds a `PredicateDTO`, so the handler returning `RoleDTO` is
/// reached; `WorkspaceDTO` holds a `RoleDTO`, two fields away, and its handler is not.
#[test]
fn typescript_one_field_down() {
    let p = Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/predicate.ts", "export class PredicateDTO {\n  a = 1;\n}\n"),
            (
                "src/role.ts",
                "import { PredicateDTO } from './predicate';\n\nexport class RoleDTO {\n  predicates: PredicateDTO[];\n}\n",
            ),
            (
                "src/workspace.ts",
                "import { RoleDTO } from './role';\n\nexport class WorkspaceDTO {\n  role: RoleDTO;\n}\n",
            ),
            (
                "src/api.ts",
                "import { RoleDTO } from './role';\nimport { WorkspaceDTO } from './workspace';\nimport { PredicateDTO } from './predicate';\n\n\
                 export class Api {\n  handlePred(): PredicateDTO {\n    return null;\n  }\n\n  \
                 handleRole(): RoleDTO {\n    return null;\n  }\n\n  \
                 handleWorkspace(): WorkspaceDTO {\n    return null;\n  }\n}\n",
            ),
        ],
        after: &[("src/predicate.ts", "export class PredicateDTO {\n  a = 1;\n  b = 2;\n}\n")],
        want: &[],
    };
    let e = walk(&p);
    type Door<'a> = (&'a str, Vec<(&'a str, Option<&'a str>)>);
    let mut got: Vec<Door> = e
        .doors
        .iter()
        .map(|d| (d.at.as_str(), d.contract.iter().map(|c| (c.ty.as_str(), c.via.as_deref())).collect()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("Api.handlePred", vec![("PredicateDTO", None)]),
            ("Api.handleRole", vec![("PredicateDTO", Some("RoleDTO"))]),
        ],
        "{:#?}",
        e.doors
    );
    assert!(e.doors.iter().all(|d| d.intended));
}

/// A type declared in an extension of another is named through it: `StatusEditor.MainView(…)`
/// renders the walked `MainView`, which sits in `extension StatusEditor`.
#[test]
fn swift_namespace_through_an_extension() {
    let p = Program {
        lang: "swift",
        doors: "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("Sources/Editor.swift", "enum StatusEditor {}\n"),
            (
                "Sources/MainView.swift",
                "extension StatusEditor {\n  struct MainView: View {\n    var body: some View {\n      Text(\"a\")\n    }\n  }\n}\n",
            ),
            (
                "Sources/Router.swift",
                "class Router {\n    func handleEditor() -> some View {\n        StatusEditor.MainView()\n    }\n}\n",
            ),
        ],
        after: &[(
            "Sources/MainView.swift",
            "extension StatusEditor {\n  struct MainView: View {\n    var body: some View {\n      Text(\"b\")\n    }\n  }\n}\n",
        )],
        want: &["Router.handleEditor"],
    };
    check(&p);
}

/// `import {Screen as SettingsScreen}` makes `SettingsScreen` the changed `Screen` in the
/// navigator, and nothing else there written `Screen` — the `<Stack.Screen>` tags around every
/// other screen are React Navigation's (social-app, 2026-12-15: 76 of 90 doors came that way).
#[test]
fn typescript_import_alias() {
    let p = Program {
        lang: "tsx",
        doors: "(jsx_self_closing_element name: (member_expression property: (property_identifier) @_s \
                (#eq? @_s \"Screen\")) (jsx_attribute (property_identifier) @_n (#eq? @_n \"name\") (string) @path)) @door.screen\n",
        before: &[
            ("src/screens/Settings.tsx", "export function Screen() {\n  return <Text>a</Text>\n}\n"),
            ("src/screens/Home.tsx", "export function HomeScreen() {\n  return <Text>h</Text>\n}\n"),
            (
                "src/Navigation.tsx",
                "import {Screen as SettingsScreen} from './screens/Settings'\n\
                 import {HomeScreen} from './screens/Home'\n\n\
                 export function Nav() {\n  return (\n    <Stack.Navigator>\n      \
                 <Stack.Screen name=\"Home\" getComponent={() => HomeScreen} />\n      \
                 <Stack.Screen name=\"Settings\" getComponent={() => SettingsScreen} />\n    \
                 </Stack.Navigator>\n  )\n}\n",
            ),
        ],
        after: &[("src/screens/Settings.tsx", "export function Screen() {\n  return <Text>b</Text>\n}\n")],
        want: &[],
    };
    let e = walk(&p);
    let got: Vec<&str> = e.doors.iter().map(|d| d.label.as_str()).collect();
    assert_eq!(got, ["screen Settings"], "{:#?}", e.doors);
}

/// Two packages each declare a `Client` with its own `start`: a change to one reaches the other
/// neither through `this.start()` inside it nor through a field the other package types `Client`.
#[test]
fn typescript_two_classes_of_one_name() {
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            (
                "src/client.ts",
                "export class Client {\n  start(): void {}\n  track(): void {\n    this.start();\n  }\n}\n",
            ),
            (
                "src/api.ts",
                "import { Client } from './client';\n\nexport class Api {\n  private c: Client;\n  \
                 handleApi(): void {\n    this.c.track();\n  }\n}\n",
            ),
            (
                "link/client.ts",
                "export class Client {\n  start(): void {}\n  track(): void {\n    this.start();\n  }\n}\n",
            ),
            (
                "link/api.ts",
                "import { Client } from './client';\n\nexport class LinkApi {\n  private c: Client;\n  \
                 handleLink(): void {\n    this.c.track();\n  }\n}\n",
            ),
        ],
        after: &[(
            "src/client.ts",
            "export class Client {\n  start(): void {\n    console.log('s');\n  }\n  track(): void {\n    this.start();\n  }\n}\n",
        )],
        want: &["Api.handleApi"],
    });
}

/// A change in a package no applied pack reads is said by that package's folder, so "nothing
/// reached" is not read as "nothing to reach". A package a pack reads, or one a door was reached
/// from, is not named. Its changed code lines are counted, and a lockfile beside them is not code.
#[test]
fn a_package_no_pack_reads_is_named() {
    let (_tmp, work, git) = repo();
    write(
        &work,
        ".murdock/frameworks/doors/framework.toml",
        "format = 1\nname = \"doors\"\nversion = \"1.0.0\"\n\n[detect]\nscope = \"package\"\n\
         files = [\"**/package.json\"]\nmatches = [\"\\\"doors\\\"\"]\n",
    );
    write(&work, ".murdock/frameworks/doors/typescript.scm", TS_DOORS);
    write(&work, "apps/desktop/package.json", "{\"dependencies\": {\"doors\": \"1\"}}\n");
    write(&work, "apps/desktop/src/main.ts", "export function handleOpen(): number {\n  return 1;\n}\n");
    write(&work, "apps/web/package.json", "{\"dependencies\": {\"router\": \"1\"}}\n");
    write(&work, "apps/web/src/routes/home.ts", "export function Home(): number {\n  return 1;\n}\n");
    write(&work, "notes/README.md", "a\n");
    write(&work, "apps/web/package-lock.json", "{}\n");
    commits_all(&work);
    write(&work, "apps/web/package-lock.json", "{\"a\": 1}\n".repeat(400));
    write(&work, "apps/desktop/src/main.ts", "export function handleOpen(): number {\n  return 2;\n}\n");
    write(&work, "apps/web/src/routes/home.ts", "export function Home(): number {\n  return 2;\n}\n");
    write(&work, "notes/README.md", "b\n");
    let packs = framework::load(&work);
    let e = reached(&work, &git, &packs);
    assert_eq!(e.unread, vec!["apps/web".to_string()], "{:#?}", e.doors);
}

/// An import too long for the old index lost its quoted path, and a name it binds then read as
/// a module: `{metrics, start, …}` from another file made `start` the one in `lib/metrics.ts`.
#[test]
fn typescript_long_import() {
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/lib/metrics.ts", "export function start(): number {\n  return 1;\n}\n"),
            ("src/other.ts", "export function start(): number {\n  return 2;\n}\n"),
            (
                "src/far.ts",
                "import {metrics, start, name0, name1, name2, name3, name4, name5, name6, name7, name8, name9, name10, name11, name12, name13, name14, name15, name16, name17, name18, name19, name20, name21, name22, name23, name24, name25, name26, name27, name28, name29} from './other';\n\n\
                 export class Far {\n  handleFar(): number {\n    return start();\n  }\n}\n",
            ),
            (
                "src/near.ts",
                "import {start} from './lib/metrics';\n\n\
                 export class Near {\n  handleNear(): number {\n    return start();\n  }\n}\n",
            ),
        ],
        after: &[("src/lib/metrics.ts", "export function start(): number {\n  return 3;\n}\n")],
        want: &["Near.handleNear"],
    });
}

/// An imported function's name written on something else is not that function, with or without
/// an alias: `Stack.Screen` is not the `Screen` the file imports.
#[test]
fn typescript_member_of_another_object() {
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            (
                "src/settings.ts",
                "export const Stack = {};\n\nexport function Screen(): number {\n  return 1;\n}\n",
            ),
            // A value the file exports is not the file: `Stack.Screen` on an imported `Stack`.
            (
                "src/named.ts",
                "import {Stack} from './settings';\n\nexport class Named {\n  handleNamed(): number {\n    \
                 return Stack.Screen();\n  }\n}\n",
            ),
            (
                "src/nav.ts",
                "import {Screen} from './settings';\n\nconst Stack = makeStack();\n\n\
                 export class Nav {\n  handleStack(): number {\n    return Stack.Screen();\n  }\n  \
                 handleBare(): number {\n    return Screen();\n  }\n}\n",
            ),
        ],
        after: &[(
            "src/settings.ts",
            "export const Stack = {};\n\nexport function Screen(): number {\n  return 2;\n}\n",
        )],
        want: &["Nav.handleBare"],
    });
}

/// A method called on what a factory function returns: reached where the factory writes what that
/// is. Where it does not, an import of the class's file says nothing of `c`.
#[test]
fn typescript_method_on_a_factory_result() {
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            (
                "src/client.ts",
                "export class Client {\n  send(): number {\n    return 1;\n  }\n}\n\n\
                 export function createClient(): Client {\n  return new Client();\n}\n\nexport function anyClient() {\n  return new Client();\n}\n",
            ),
            (
                "src/api.ts",
                "import {createClient, anyClient} from './client';\n\nexport class Api {\n  handleApi(): number {\n    \
                 const c = createClient();\n    return c.send();\n  }\n\n  handleAny(): number {\n    const c = anyClient();\n    return c.send();\n  }\n}\n",
            ),
        ],
        after: &[(
            "src/client.ts",
            "export class Client {\n  send(): number {\n    return 2;\n  }\n}\n\n\
             export function createClient(): Client {\n  return new Client();\n}\n\nexport function anyClient() {\n  return new Client();\n}\n",
        )],
        want: &["Api.handleApi"],
    });
}

/// A method is reached through what its receiver is known to be, never through an import of its
/// file alone: `response.send()` in a file that imports `Notification` is not `Notification.send`.
/// Known: the class itself, a constant the file makes at its top, a local reassigned after its
/// declaration, a field declared in the constructor, an instance of a class the file constructs.
#[test]
fn javascript_method_by_its_receiver() {
    check(&Program {
        lang: "javascript",
        doors: TS_DOORS,
        before: &[
            (
                "src/notification.js",
                "export class Notification {\n  send() {\n    return 1;\n  }\n\n  \
                 static getInstance() {\n    return new Notification();\n  }\n}\n",
            ),
            (
                "src/server.js",
                "import { Notification } from './notification';\n\nexport class Server {\n  \
                 handleResponse(response) {\n    return response.send();\n  }\n\n  \
                 handleStatic() {\n    return Notification.send();\n  }\n}\n",
            ),
            (
                "src/singleton.js",
                "import { Notification } from './notification';\n\nconst notifier = Notification.getInstance();\n\n\
                 export class Singleton {\n  handleSingleton() {\n    return notifier.send();\n  }\n}\n",
            ),
            (
                "src/registry.js",
                "import { Notification } from './notification';\n\nexport class Registry {\n  \
                 constructor() {\n    this.list = { main: new Notification() };\n  }\n\n  \
                 handleLookup(type) {\n    return this.list[type].send();\n  }\n}\n",
            ),
        ],
        after: &[(
            "src/notification.js",
            "export class Notification {\n  send() {\n    return 2;\n  }\n\n  \
             static getInstance() {\n    return new Notification();\n  }\n}\n",
        )],
        want: &["Server.handleStatic", "Singleton.handleSingleton", "Registry.handleLookup"],
    });
}

/// A field declared in the constructor's parameters is typed there.
#[test]
fn typescript_constructor_parameter_field() {
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[
            ("src/user.ts", "export class UserService {\n  rotate(): number {\n    return 1;\n  }\n}\n"),
            ("src/other.ts", "export class Other {\n  rotate(): number {\n    return 1;\n  }\n}\n"),
            (
                "src/controller.ts",
                "import { UserService } from './user';\nimport { Other } from './other';\n\n\
                 export class Controller {\n  constructor(\n    private readonly users: UserService,\n    \
                 private readonly other: Other\n  ) {}\n\n  handleUsers(): number {\n    \
                 return this.users.rotate();\n  }\n\n  handleOther(): number {\n    return this.other.rotate();\n  }\n}\n",
            ),
        ],
        after: &[(
            "src/user.ts",
            "export class UserService {\n  rotate(): number {\n    return 2;\n  }\n}\n",
        )],
        want: &["Controller.handleUsers"],
    });
}

/// A constructor's change is in the field it stores: what reads that field is reached, and what
/// reads another field it stores is not.
#[test]
fn typescript_constructor_stores_a_field() {
    macro_rules! billing {
        ($version:literal) => {
            concat!(
                "export class Billing {\n  private client: Client;\n  private log: Log;\n\n  constructor() {\n    ",
                "this.log = new Log();\n    this.client = new Client(\n      {\n        version: '",
                $version,
                "'\n      }\n    );\n  }\n\n  handleCheckout(): number {\n    return this.client.charge();\n  }\n\n  ",
                "handleAudit(): number {\n    return this.log.write();\n  }\n}\n"
            )
        };
    }
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[("src/billing.ts", billing!("1"))],
        after: &[("src/billing.ts", billing!("2"))],
        want: &["Billing.handleCheckout"],
    });
}

/// A line a constructor gains is the one at its place: the `});` it adds is not the `});` that
/// closes the object another field stores.
#[test]
fn typescript_constructor_gains_a_line_another_statement_writes() {
    macro_rules! billing {
        ($extra:literal) => {
            concat!(
                "export class Billing {\n  private client: Client;\n\n  constructor() {\n",
                $extra,
                "    this.client = new Client({\n      version: 1\n    });\n  }\n\n  ",
                "handleCheckout(): number {\n    return this.client.charge();\n  }\n}\n"
            )
        };
    }
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: &[("src/billing.ts", billing!(""))],
        after: &[("src/billing.ts", billing!("    register(() => {\n      return 1;\n    });\n"))],
        want: &[],
    });
}

/// A local assigned again after its declaration (`loan = loan.withClient()`) is still what it was
/// declared as.
#[test]
fn java_local_assigned_again() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            (
                "src/Loan.java",
                "class Loan {\n    Loan withClient() { return this; }\n    int template() { return 1; }\n}\n",
            ),
            (
                "src/Api.java",
                "class Api {\n    int handleTemplate() {\n        Loan loan = new Loan();\n        \
                 loan = loan.withClient();\n        return loan.template();\n    }\n}\n",
            ),
        ],
        after: &[(
            "src/Loan.java",
            "class Loan {\n    Loan withClient() { return this; }\n    int template() { return 2; }\n}\n",
        )],
        want: &["Api.handleTemplate"],
    });
}

/// A method added to a builder every handler makes: what is new runs only where the new method
/// is called, not wherever the builder is.
#[test]
fn java_method_added_to_a_builder() {
    const BEFORE: &str =
        "class Builder {\n    Builder loan() { return this; }\n\n    Builder client() { return this; }\n}\n";
    const AFTER: &str = "class Builder {\n    Builder loan() { return this; }\n\n    \
                         Builder recalculate() {\n        return this;\n    }\n\n    \
                         Builder client() { return this; }\n}\n";
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/Builder.java", BEFORE),
            (
                "src/Api.java",
                "class Api {\n    void handleLoan() { new Builder().loan(); }\n    \
                 void handleClient() { new Builder().client(); }\n}\n",
            ),
        ],
        after: &[
            ("src/Builder.java", AFTER),
            (
                "src/Api.java",
                "class Api {\n    void handleLoan() { new Builder().loan(); }\n    \
                 void handleClient() { new Builder().client(); }\n    \
                 void handleRecalculate() { new Builder().recalculate(); }\n}\n",
            ),
        ],
        want: &["Api.handleRecalculate"],
    });
}

/// A type whose own line changes beside an edited method is changed itself, though the hunk is
/// the method's too: `extends A` made `extends B` changes what `start()` on it runs.
#[test]
fn java_base_changed_beside_a_method() {
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: &[
            ("src/A.java", "class A {\n    int start() {\n        return 1;\n    }\n}\n"),
            ("src/B.java", "class B {\n    int start() {\n        return 2;\n    }\n}\n"),
            ("src/Svc.java", "class Svc extends A {\n    int work() {\n        return 1;\n    }\n}\n"),
            (
                "src/Api.java",
                "class Api {\n    int handleStart() {\n        Svc s = new Svc();\n        return s.start();\n    }\n}\n",
            ),
        ],
        after: &[("src/Svc.java", "class Svc extends B {\n    int work() {\n        return 2;\n    }\n}\n")],
        want: &["Api.handleStart"],
    });
}

/// Two overloads of one name: the change is in one, and a call is the one its arguments fill.
#[test]
fn java_overloads() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            (
                "src/Repo.java",
                "class Repo {\n    int query(boolean all) {\n        return 1;\n    }\n\n    \
                 int query() {\n        return 2;\n    }\n}\n",
            ),
            (
                "src/Api.java",
                "class Api {\n    Repo repo = new Repo();\n    int handleAll() { return repo.query(true); }\n    \
                 int handleTags() { return repo.query(); }\n}\n",
            ),
        ],
        after: &[(
            "src/Repo.java",
            "class Repo {\n    int query(boolean all) {\n        return 1;\n    }\n\n    \
             int query() {\n        return 3;\n    }\n}\n",
        )],
        want: &["Api.handleTags"],
    });
}

/// A call whose arguments cannot be counted for certain is kept: `new HashMap<String, Long>()`
/// is one argument, not two.
#[test]
fn java_overload_called_with_a_generic() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            (
                "src/Repo.java",
                "class Repo {\n    int query(Map<String, Long> m) {\n        return 1;\n    }\n\n    \
                 int query() {\n        return 2;\n    }\n}\n",
            ),
            (
                "src/Api.java",
                "class Api {\n    Repo repo = new Repo();\n    \
                 int handleMap() { return repo.query(new HashMap<String, Long>()); }\n    \
                 int handleTags() { return repo.query(); }\n}\n",
            ),
        ],
        after: &[(
            "src/Repo.java",
            "class Repo {\n    int query(Map<String, Long> m) {\n        return 3;\n    }\n\n    \
             int query() {\n        return 2;\n    }\n}\n",
        )],
        want: &["Api.handleMap"],
    });
}

/// Of two overloads taking one argument each, a call passing a local whose type is written is
/// the one that takes that type.
#[test]
fn java_overload_picked_by_a_typed_argument() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            (
                "src/Loans.java",
                "class Loans {\n    Loan load(Long id) {\n        return find(id);\n    }\n\n    \
                 Loan load(Command command) {\n        return create(command);\n    }\n}\n",
            ),
            (
                "src/Api.java",
                "class Api {\n    Loans loans = new Loans();\n    \
                 Loan handleGet(Long loanId) { return loans.load(loanId); }\n    \
                 Loan handleCreate(Command command) { return loans.load(command); }\n}\n",
            ),
        ],
        after: &[(
            "src/Loans.java",
            "class Loans {\n    Loan load(Long id) {\n        return find(id);\n    }\n\n    \
             Loan load(Command command) {\n        return create(command, true);\n    }\n}\n",
        )],
        want: &["Api.handleCreate"],
    });
}

/// A class implementing one of an interface's overloads is reached through that one alone,
/// when its parameter types say which: not through the other, whose caller passes its type.
#[test]
fn java_implementation_of_one_overload() {
    check(&Program {
        lang: "java",
        doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            (
                "src/Loans.java",
                "interface Loans {\n    Loan load(Long id);\n\n    Loan load(Command command);\n}\n",
            ),
            (
                "src/LoansImpl.java",
                "class LoansImpl implements Loans {\n    public Loan load(Long id) {\n        return find(id);\n    }\n\n    \
                 public Loan load(Command command) {\n        return create(command);\n    }\n}\n",
            ),
            (
                "src/Api.java",
                "class Api {\n    Loans loans;\n    \
                 Loan handleGet(Long loanId) { return loans.load(loanId); }\n    \
                 Loan handleCreate() { return loans.load(request.command()); }\n}\n",
            ),
        ],
        after: &[(
            "src/LoansImpl.java",
            "class LoansImpl implements Loans {\n    public Loan load(Long id) {\n        return find(id);\n    }\n\n    \
             public Loan load(Command command) {\n        return create(command, true);\n    }\n}\n",
        )],
        want: &["Api.handleCreate"],
    });
}

/// One of many implementations of an interface is picked as the program runs: a call through
/// the interface reaches no one of them. One of two still is.
#[test]
fn java_one_of_many_implementations() {
    let program = |many: usize| {
        let handler = |n: usize, body: &str| {
            (
                format!("src/H{n}.java"),
                format!(
                    "class H{n} implements Handler {{\n    public int process() {{\n        return {body};\n    }}\n}}\n"
                ),
            )
        };
        let mut before: Vec<(String, String)> = (1..=many).map(|n| handler(n, "1")).collect();
        before.push(("src/Handler.java".into(), "interface Handler {\n    int process();\n}\n".into()));
        before.push((
            "src/Api.java".into(),
            "class Api {\n    Handler handler;\n    int handleCommand() {\n        return handler.process();\n    }\n}\n".into(),
        ));
        Program {
            lang: "java",
            doors: "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
            before: leak(before),
            after: leak(vec![handler(1, "2")]),
            want: &[],
        }
    };
    let many = walk(&program(21));
    assert!(many.doors.is_empty(), "a plug-in point");
    assert_eq!(
        many.limits,
        vec![
            "a call through a type with more than 20 implementations is not followed to one of them: `Handler` (21)"
                .to_string()
        ],
        "and the walk says so"
    );
    let two = walk(&program(2));
    assert_eq!(two.doors.iter().map(|d| d.at.as_str()).collect::<Vec<_>>(), vec!["Api.handleCommand"]);
}

fn leak(v: Vec<(String, String)>) -> &'static [(&'static str, &'static str)] {
    Box::leak(
        v.into_iter()
            .map(|(p, t)| (&*Box::leak(p.into_boxed_str()), &*Box::leak(t.into_boxed_str())))
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    )
}

const JAVA_DOORS: &str =
    "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n";

/// Implementations counted through the interfaces between: three sub-interfaces of `Handler`
/// with seven each make `Handler` a plug-in point, though only three name it.
#[test]
fn java_plug_in_point_behind_interfaces() {
    let mut before: Vec<(String, String)> =
        vec![("src/Handler.java".into(), "interface Handler {\n    int process();\n}\n".into())];
    let handler = |n: usize, body: &str| {
        (
            format!("src/H{n}.java"),
            format!(
                "class H{n} implements Kind{} {{\n    public int process() {{\n        return {body};\n    }}\n}}\n",
                n % 3
            ),
        )
    };
    for k in 0..3 {
        before.push((format!("src/Kind{k}.java"), format!("interface Kind{k} extends Handler {{\n}}\n")));
    }
    before.extend((1..=21).map(|n| handler(n, "1")));
    before.push((
        "src/Api.java".into(),
        "class Api {\n    Handler handler;\n    Kind1 kind;\n    \
         int handleAny() {\n        return handler.process();\n    }\n    \
         int handleKind() {\n        return kind.process();\n    }\n}\n"
            .into(),
    ));
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: leak(before),
        after: leak(vec![handler(1, "2")]),
        want: &["Api.handleKind"],
    });
}

/// A base class's own method calling the one a subclass overrides runs it on that subclass:
/// `run()` on a `J1` reaches `J1.step` through `BaseJob.run`, however many jobs extend `BaseJob`.
#[test]
fn java_base_class_calls_its_plug_in() {
    let job = |n: usize, body: &str| {
        (
            format!("src/J{n}.java"),
            format!(
                "class J{n} extends BaseJob {{\n    protected int step() {{\n        return {body};\n    }}\n}}\n"
            ),
        )
    };
    let mut before: Vec<(String, String)> = (1..=21).map(|n| job(n, "1")).collect();
    before.push((
        "src/BaseJob.java".into(),
        "abstract class BaseJob {\n    protected abstract int step();\n\n    \
         public int run() {\n        return step();\n    }\n}\n"
            .into(),
    ));
    before.push((
        "src/Api.java".into(),
        "class Api {\n    BaseJob job;\n    int handleJob() {\n        J1 j = new J1();\n        return j.run();\n    }\n    \
         int handlePicked() {\n        return job.step();\n    }\n}\n"
            .into(),
    ));
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: leak(before),
        after: leak(vec![job(1, "2")]),
        want: &["Api.handleJob"],
    });
}

/// Implementations are counted for the type they mean: two packages each declare a `Handler`,
/// and neither has more than twenty.
#[test]
fn java_namesake_interfaces_counted_apart() {
    let handler = |pkg: &str, n: usize, body: &str| {
        (
            format!("src/{pkg}/H{n}.java"),
            format!(
                "package {pkg};\n\nclass H{n} implements Handler {{\n    public int process() {{\n        return {body};\n    }}\n}}\n"
            ),
        )
    };
    let mut before: Vec<(String, String)> = Vec::new();
    for pkg in ["a", "b"] {
        before.push((
            format!("src/{pkg}/Handler.java"),
            format!("package {pkg};\n\ninterface Handler {{\n    int process();\n}}\n"),
        ));
    }
    before.extend((1..=15).map(|n| handler("a", n, "1")));
    before.extend((1..=10).map(|n| handler("b", n, "1")));
    before.push((
        "src/a/Api.java".into(),
        "package a;\n\nclass Api {\n    Handler handler;\n    int handleCommand() {\n        return handler.process();\n    }\n}\n"
            .into(),
    ));
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: leak(before),
        after: leak(vec![handler("a", 1, "2")]),
        want: &["Api.handleCommand"],
    });
}

/// Each declaration is reached by its fewest calls: `c` is two calls from `s0` through `b`, whose
/// local function calls `s0` (free: it is `b`'s own code), and three through `a1` and `m`, which
/// the walk meets first. By the longer way the handler is past the seven-call limit.
#[test]
fn typescript_shortest_way_through_a_local_function() {
    let app = |body: &str| {
        format!(
            "export function s0(): number {{ return {body}; }}\n\
             export function a1(): number {{ return s0(); }}\n\
             export function m(): number {{ return a1(); }}\n\
             export function b(): number {{\n  function inner(): number {{ return s0(); }}\n  return inner();\n}}\n\
             export function c(): number {{ return m() + b(); }}\n\
             export function d1(): number {{ return c(); }}\n\
             export function d2(): number {{ return d1(); }}\n\
             export function d3(): number {{ return d2(); }}\n\
             export function d4(): number {{ return d3(); }}\n\
             export class Api {{\n  handleX(): number {{ return d4(); }}\n}}\n"
        )
    };
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: leak(vec![("src/app.ts".into(), app("1"))]),
        after: leak(vec![("src/app.ts".into(), app("2"))]),
        want: &["Api.handleX"],
    });
}

/// A route registered by a call with its handler written inline: a local the handler makes types
/// the call on it, and an untyped one is not followed.
#[test]
fn javascript_inline_handler_local() {
    let (_tmp, work, git) = repo();
    doors_are(
        &work,
        "javascript",
        "(call_expression function: (member_expression property: (property_identifier) @_m (#eq? @_m \"get\")) \
         arguments: (arguments . (string (string_fragment) @path))) @door.route\n",
    );
    write(&work, "src/calc.js", "export class Calc {\n  ratio() {\n    return 1;\n  }\n}\n");
    write(
        &work,
        "src/router.js",
        "import { Calc } from './calc';\n\nrouter.get('/typed', async (req, res) => {\n  \
         const calc = await Calc.make(req.id);\n  res.json(calc.ratio());\n});\n\n\
         router.get('/loose', async (req, res) => {\n  res.json(req.ratio());\n});\n",
    );
    commits_all(&work);
    write(&work, "src/calc.js", "export class Calc {\n  ratio() {\n    return 2;\n  }\n}\n");
    let e = reached(&work, &git, &framework::load(&work));
    let got: Vec<&str> = e.doors.iter().map(|d| d.label.as_str()).collect();
    assert_eq!(got.len(), 1, "{:#?}", e.doors);
    assert!(got[0].contains("/typed"), "{got:?}");
}

/// The doors a JavaScript repository reaches with the `handle…` door pack and a `setTimeout(…)` job
/// registered by a call, by label.
fn walk_js(before: &[(&str, &str)], after: &[(&str, &str)]) -> BTreeSet<String> {
    let (_tmp, work, git) = repo();
    write(
        &work,
        ".murdock/frameworks/doors/framework.toml",
        "format = 1\nname = \"doors\"\nversion = \"1.0.0\"\n\n[labels]\njob = \"job timer\"\n",
    );
    write(
        &work,
        ".murdock/frameworks/doors/javascript.scm",
        format!(
            "{TS_DOORS}(call_expression function: (identifier) @_t (#eq? @_t \"setTimeout\")) @door.job\n"
        ),
    );
    files_of(&work, before);
    commits_all(&work);
    files_of(&work, after);
    let e = reached(&work, &git, &framework::load(&work));
    e.doors.iter().map(|d| if d.at.is_empty() { d.label.clone() } else { d.at.clone() }).collect()
}

/// A closure a method declares is seen only inside that method, so a bare use of its name there is
/// a use of it: `beat()` in `safeBeat`, and `setTimeout(safeBeat, …)` hands it to a timer, a door.
/// The method's other closure of another name, and a function elsewhere that declares its own
/// `beat`, are not reached.
#[test]
fn javascript_closure_reaches_its_timer() {
    let before = "function check() {\n  return 1;\n}\n\n\
        export class Monitor {\n  start() {\n    const beat = async () => {\n      check();\n    };\n\n    \
        const safeBeat = async () => {\n      await beat();\n      this.timer = setTimeout(safeBeat, 10);\n    };\n\n    \
        const unused = () => 0;\n    safeBeat();\n  }\n}\n\n\
        export class Other {\n  handleOther() {\n    const beat = () => 0;\n    return beat();\n  }\n}\n";
    let after = before.replace("return 1;", "return 2;");
    let got = walk_js(&[("src/monitor.js", before)], &[("src/monitor.js", &after)]);
    assert_eq!(got, BTreeSet::from(["job timer".to_string()]), "{got:?}");
}

/// A function handed to a call as an argument runs where it is passed: `[1].map(tick)` reaches
/// `tick` from `handleList`. A bare name handed on is not a method of the class: `isAfter(start)`
/// in a class that shares a base with `start`'s is a local.
#[test]
fn javascript_function_passed_as_an_argument() {
    let before = "export class Base {}\n\nexport function tick() {\n  return 1;\n}\n\n\
        export class Api extends Base {\n  handleList() {\n    return [1].map(tick);\n  }\n\n  \
        start() {\n    return 1;\n  }\n}\n\n\
        export class Window extends Base {\n  handleWindow() {\n    const start = 1;\n    return isAfter(start);\n  }\n}\n";
    let after = before
        .replace("return 1;\n}\n\nexport class Api", "return 2;\n}\n\nexport class Api")
        .replace("start() {\n    return 1;", "start() {\n    return 2;");
    let got = walk_js(&[("src/api.js", before)], &[("src/api.js", &after)]);
    assert_eq!(got, BTreeSet::from(["Api.handleList".to_string()]), "{got:?}");
}

/// A value a function makes over several lines and never names again is that function's code: the
/// walk goes on from the function. Swift's pack reads `let result = …` as a declaration.
#[test]
fn swift_local_value_is_its_function() {
    let api = |body: &str| {
        format!(
            "func compute(_ n: Int) -> Int {{\n    return {body}\n}}\n\n\
             class Api {{\n    func handleCompute() {{\n        let result = compute(\n            1\n        )\n    }}\n}}\n"
        )
    };
    let leak = |s: String| &*Box::leak(s.into_boxed_str());
    check(&Program {
        lang: "swift",
        doors: SWIFT_DOORS,
        before: Box::leak(Box::new([("Sources/Api.swift", leak(api("n")))])),
        after: Box::leak(Box::new([("Sources/Api.swift", leak(api("n + 1")))])),
        want: &["Api.handleCompute"],
    });
}

/// A field changed in a class reaches the code that reads it, not every user of the class: a
/// singleton's `getInstance` fills its one instance, and a caller that only takes the instance
/// and reads another member is not reached. A static factory that returns a new object hands
/// that object on, and its callers are reached.
#[test]
fn typescript_changed_field_not_the_whole_class() {
    let before = "export class Calc {\n  limit = 1;\n  socketPath = '/tmp/s';\n  static instance: Calc | null = null;\n\n  \
        static getInstance(): Calc {\n    if (!Calc.instance) {\n      Calc.instance = new Calc();\n    }\n    return Calc.instance;\n  }\n\n  \
        ratio(): number {\n    return this.limit;\n  }\n}\n";
    let after = before.replace("limit = 1;", "limit = 2;");
    let api = "import { Calc } from './calc';\n\nexport class Api {\n  handleRatio(): number {\n    \
        const calc = Calc.getInstance();\n    return calc.ratio();\n  }\n\n  handlePath(): string {\n    \
        return Calc.getInstance().socketPath;\n  }\n}\n";
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: Box::leak(Box::new([("src/calc.ts", before), ("src/api.ts", api)])),
        after: Box::leak(Box::new([("src/calc.ts", &*Box::leak(after.into_boxed_str()))])),
        want: &["Api.handleRatio"],
    });
    let dto =
        "export class Data {\n  id = 1;\n\n  static template(): Data {\n    return new Data();\n  }\n}\n";
    let dto_after = dto.replace("id = 1;", "id = 1;\n  kind = 'x';");
    let api = "import { Data } from './data';\n\nexport class Api {\n  handleTemplate(): string {\n    \
        return JSON.stringify(Data.template());\n  }\n}\n";
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: Box::leak(Box::new([("src/data.ts", dto), ("src/api.ts", api)])),
        after: Box::leak(Box::new([("src/data.ts", &*Box::leak(dto_after.into_boxed_str()))])),
        want: &["Api.handleTemplate"],
    });
}

/// Making an object calls its constructor: a changed constructor reaches whoever makes one new,
/// and a method called on the object made (`new Report().render()`) is the made type's. A
/// singleton's accessor makes its one instance once: whoever asks for it runs no constructor.
#[test]
fn typescript_constructor_is_called_where_its_class_is_made() {
    let report = "export class Report {\n  rows: number;\n\n  constructor() {\n    this.rows = 1;\n  }\n\n  \
        render(): number {\n    return 0;\n  }\n}\n";
    let server = "export class Server {\n  static instance: Server | null = null;\n  port: number;\n\n  \
        constructor() {\n    this.port = 1;\n  }\n\n  static getInstance(): Server {\n    if (!Server.instance) {\n      \
        Server.instance = new Server();\n    }\n    return Server.instance;\n  }\n\n  name(): string {\n    return 's';\n  }\n}\n";
    let api = "import { Report } from './report';\nimport { Server } from './server';\n\nexport class Api {\n  \
        handleReport(): number {\n    return new Report().render();\n  }\n\n  \
        handleName(): string {\n    return Server.getInstance().name();\n  }\n}\n";
    let leak = |s: String| &*Box::leak(s.into_boxed_str());
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: Box::leak(Box::new([
            ("src/report.ts", report),
            ("src/server.ts", server),
            ("src/api.ts", api),
        ])),
        after: Box::leak(Box::new([
            ("src/report.ts", leak(report.replace("this.rows = 1;", "this.rows = 2;"))),
            ("src/server.ts", leak(server.replace("this.port = 1;", "this.port = 2;"))),
        ])),
        want: &["Api.handleReport"],
    });
}

/// A door is one way in, not the only one: a provider's `send` that a pack marks as a door (entered by
/// a lookup by string) is also called by a route, and both are listed.
#[test]
fn javascript_a_door_does_not_end_the_walk() {
    let before = "function format() {\n  return 1;\n}\n\nexport class Provider {\n  handleSend() {\n    return format();\n  }\n}\n\n\
        export class Route {\n  handleRoute() {\n    const p = new Provider();\n    return p.handleSend();\n  }\n}\n";
    let after = before.replace("return 1;", "return 2;");
    let got = walk_js(&[("src/send.js", before)], &[("src/send.js", &after)]);
    assert_eq!(
        got,
        BTreeSet::from(["Provider.handleSend".to_string(), "Route.handleRoute".to_string()]),
        "{got:?}"
    );
}

/// A change in the repository's own package, at its root, that no pack reads is said as `.`.
#[test]
fn the_root_package_no_pack_reads_is_named() {
    let (_tmp, work, git) = repo();
    write(
        &work,
        ".murdock/frameworks/doors/framework.toml",
        "format = 1\nname = \"doors\"\nversion = \"1.0.0\"\n\n[detect]\nscope = \"package\"\n\
         files = [\"**/package.json\"]\nmatches = [\"\\\"doors\\\"\"]\n",
    );
    write(&work, ".murdock/frameworks/doors/typescript.scm", TS_DOORS);
    write(&work, "package.json", "{\"name\": \"root\"}\n");
    write(&work, "apps/api/package.json", "{\"dependencies\": {\"doors\": \"1\"}}\n");
    write(&work, "apps/api/src/main.ts", "export function handleOpen(): number {\n  return 1;\n}\n");
    write(&work, "src/util.ts", "export function util(): number {\n  return 1;\n}\n");
    commits_all(&work);
    write(&work, "src/util.ts", "export function util(): number {\n  return 2;\n}\n");
    let packs = framework::load(&work);
    let e = reached(&work, &git, &packs);
    assert_eq!(e.unread, vec![".".to_string()], "{:#?}", e.doors);
}

/// Overloads that differ where an argument's type is not known are both candidates: `repo.find(id)`
/// may return what either takes, so the call is not dropped for its first argument alone.
#[test]
fn java_overload_kept_where_an_argument_type_is_unknown() {
    let store = "class Store {\n    void save(Object key, Loan loan) {\n        int x = 1;\n    }\n\n    \
        void save(Long id, Rate rate) {\n        int y = 1;\n    }\n}\n";
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: Box::leak(Box::new([
            ("src/Store.java", store),
            (
                "src/Api.java",
                "class Api {\n    Store s = new Store();\n    Repo repo;\n    void handleSave(Long id) {\n        \
                 s.save(id, repo.find(id));\n    }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([("src/Store.java", &*store.replace("int x = 1;", "int x = 2;").leak())])),
        want: &["Api.handleSave"],
    });
}

/// A function handed to another as an argument runs there, in Python too.
#[test]
fn python_function_handed_on_is_reached() {
    let src = "def load():\n    return 1\n\n\ndef run(f, n):\n    return f()\n\n\ndef handle_a():\n    return run(load, 1)\n";
    check(&Program {
        lang: "python",
        doors: "(function_definition name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: Box::leak(Box::new([("app/jobs.py", src)])),
        after: Box::leak(Box::new([("app/jobs.py", &*src.replace("return 1", "return 2").leak())])),
        want: &["handle_a"],
    });
}

/// A singleton made in its own static field, written bare (Java) or with `??=` (TypeScript), is
/// made once: its users are not reached through its constructor.
#[test]
fn a_singleton_kept_in_its_own_field_is_not_made_by_its_users() {
    let db = "class Db {\n    private static Db instance;\n    private int n;\n\n    Db() {\n        n = 1;\n    }\n\n    \
        static Db get() {\n        if (instance == null) {\n            instance = new Db();\n        }\n        \
        return instance;\n    }\n\n    int count() {\n        return n;\n    }\n}\n";
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: Box::leak(Box::new([
            ("src/Db.java", db),
            (
                "src/Api.java",
                "class Api {\n    int handleCount() {\n        return Db.get().count();\n    }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([("src/Db.java", &*db.replace("n = 1;", "n = 2;").leak())])),
        want: &[],
    });
    let cache = "export class Cache {\n  static instance: Cache | undefined;\n  size = 0;\n\n  constructor() {\n    \
        this.size = 1;\n  }\n\n  static get(): Cache {\n    Cache.instance ??= new Cache();\n    return Cache.instance;\n  \
        }\n\n  count(): number {\n    return this.size;\n  }\n}\n";
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: Box::leak(Box::new([
            ("src/cache.ts", cache),
            (
                "src/api.ts",
                "import { Cache } from './cache';\n\nexport class Api {\n  handleSize(): number {\n    \
                 return Cache.get().count();\n  }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([(
            "src/cache.ts",
            &*cache.replace("this.size = 1;", "this.size = 2;").leak(),
        )])),
        want: &[],
    });
}

/// A field each object has, given a new object of its own class (`next = new Node(v)`,
/// `this.left = new Tree()`), is no singleton: the method that makes it makes one each time, so
/// its callers are reached through the constructor.
#[test]
fn a_new_object_in_a_field_of_each_is_made_by_its_method() {
    let node = "class Node {\n    Node next;\n    int v;\n\n    Node(int v) {\n        this.v = v;\n    }\n\n    \
        void add(int v) {\n        next = new Node(v);\n    }\n}\n";
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: Box::leak(Box::new([
            ("src/Node.java", node),
            (
                "src/Api.java",
                "class Api {\n    private Node head;\n\n    void handleAdd() {\n        head.add(2);\n    }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([(
            "src/Node.java",
            &*node.replace("this.v = v;", "this.v = v + 1;").leak(),
        )])),
        want: &["Api.handleAdd"],
    });
    let tree = "export class Tree {\n  left: Tree | undefined;\n  size = 0;\n\n  constructor() {\n    this.size = 1;\n  \
        }\n\n  grow(): void {\n    this.left = new Tree();\n  }\n}\n";
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: Box::leak(Box::new([
            ("src/tree.ts", tree),
            (
                "src/api.ts",
                "import { Tree } from './tree';\n\nexport class Api {\n  private tree: Tree = new Tree();\n\n  \
                 handleGrow(): void {\n    this.tree.grow();\n  }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([(
            "src/tree.ts",
            &*tree.replace("this.size = 1;", "this.size = 2;").leak(),
        )])),
        want: &["Api.handleGrow"],
    });
}

/// In JavaScript a static method's `this` is the class: `this.instance = new Store()` there keeps
/// one, and its users are not reached through the constructor.
#[test]
fn a_singleton_kept_on_this_in_a_static_method() {
    let store = "export class Store {\n  constructor() {\n    this.size = 1;\n  }\n\n  static get() {\n    \
        if (!this.instance) {\n      this.instance = new Store();\n    }\n    return this.instance;\n  }\n\n  \
        count() {\n    return this.size;\n  }\n}\n";
    check(&Program {
        lang: "javascript",
        doors: "(method_definition name: (property_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: Box::leak(Box::new([
            ("src/store.js", store),
            (
                "src/api.js",
                "import { Store } from './store';\n\nexport class Api {\n  handleCount() {\n    return Store.get().count();\n  \
                 }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([(
            "src/store.js",
            &*store.replace("this.size = 1;", "this.size = 2;").leak(),
        )])),
        want: &[],
    });
}

/// A type named on a line beside a static called on it (`List<Calc> xs = Calc.all();`) is used
/// there as a type, not only as the receiver of the static.
#[test]
fn java_type_used_beside_its_static_is_reached() {
    let calc = "import java.util.List;\n\nclass Calc {\n    int limit;\n\n    static Calc one() {\n        return null;\n    \
        }\n\n    static List<Calc> all() {\n        return null;\n    }\n}\n";
    check(&Program {
        lang: "java",
        doors: JAVA_DOORS,
        before: Box::leak(Box::new([
            ("src/Calc.java", calc),
            (
                "src/Api.java",
                "import java.util.List;\n\nclass Api {\n    int handleA() {\n        List<Calc> xs = Calc.all();\n        \
                 return xs.size();\n    }\n\n    Calc handleB() { return Calc.one(); }\n}\n",
            ),
        ])),
        after: Box::leak(Box::new([(
            "src/Calc.java",
            &*calc.replace("    int limit;\n", "    int limit;\n    int extra;\n").leak(),
        )])),
        want: &["Api.handleA", "Api.handleB"],
    });
}

/// A function handed on inside an object or an array argument (`use({ a, load })`, `use([load])`)
/// runs where it is passed.
#[test]
fn typescript_function_inside_an_object_or_array_argument_is_reached() {
    let src = "function load(): number {\n  return 1;\n}\n\nfunction use(x: unknown): number {\n  return 0;\n}\n\n\
        export class Api {\n  handleObject(): number {\n    return use({ a: 1, load, b: 2 });\n  }\n\n  \
        handleArray(): number {\n    return use([1, load, 2]);\n  }\n}\n";
    check(&Program {
        lang: "typescript",
        doors: TS_DOORS,
        before: Box::leak(Box::new([("src/api.ts", src)])),
        after: Box::leak(Box::new([("src/api.ts", &*src.replace("return 1;", "return 2;").leak())])),
        want: &["Api.handleArray", "Api.handleObject"],
    });
}

/// At its limit the walk takes in no more declarations, and which it holds does not hang on the
/// order the changes are met in: each level is walked by file and declaration.
#[test]
fn the_limit_ends_the_walk_the_same_whichever_order() {
    let (_tmp, work, git) = repo();
    doors_are(&work, "typescript", TS_DOORS);
    let src = "export function a(): number {\n  return 1;\n}\n\nexport function b(): number {\n  return 1;\n}\n\n\
        export class Api {\n  handleA1(): number {\n    return a();\n  }\n\n  handleA2(): number {\n    return a();\n  }\n\n  \
        handleB1(): number {\n    return b();\n  }\n}\n\nexport class Web {\n  handleDeep(): number {\n    \
        return new Api().handleA1();\n  }\n}\n";
    write(&work, "src/api.ts", src);
    commits_all(&work);
    write(&work, "src/api.ts", src.replace("return 1;", "return 2;"));
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let diff = git.diff_staged().unwrap();
    let found = impact(&git, &diff, None, &index);
    let packs = framework::load(&work);
    let doors = |touched: &[_]| {
        let e = entrypoints_within(&index, &git, None, &diff, touched, &packs, 4);
        let mut at: Vec<String> = e.doors.iter().map(|d| d.at.clone()).collect();
        at.sort();
        (at, e.truncated)
    };
    let mut reversed = found.touched.clone();
    reversed.reverse();
    // `a` and `b`, then `a`'s two callers: `b`'s is left out whichever was changed first.
    let want = (vec!["Api.handleA1".to_string(), "Api.handleA2".into()], true);
    assert_eq!(doors(&found.touched), want);
    assert_eq!(doors(&reversed), want);
}

/// A handler for each way `lang` takes a `Plan` out of something, each calling `told` on it, beside
/// the same with an `Other` that declares its own `told` and with what nothing types: only the first
/// are reached by an edit of `Plan.told`.
fn parts(
    lang: &'static str,
    doors: &'static str,
    plan: (&'static str, &str),
    rest: &[(&str, &str)],
    want: &[&str],
) {
    let own = |v: &str| -> &'static str { v.to_string().leak() };
    let mut before = vec![(plan.0, own(plan.1))];
    before.extend(rest.iter().map(|(p, t)| (own(p), own(t))));
    assert!(plan.1.contains("\"a\""));
    check(&Program {
        lang,
        doors,
        before: before.leak(),
        after: vec![(plan.0, own(&plan.1.replace("\"a\"", "\"b\"")))].leak(),
        want: want.iter().map(|w| own(w)).collect::<Vec<_>>().leak(),
    });
}

/// `Run::Fold(plan, _)`: the declaration of the variant says what `plan` is, through the `Box` it
/// is kept in, and which of two types called `Plan` it means.
#[test]
fn rust_a_variable_taken_out_of_a_pattern_has_its_type() {
    parts(
        "rust",
        "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        (
            "src/fold.rs",
            "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> String {\n        \"a\".into()\n    }\n}\n",
        ),
        &[
            (
                "src/merge.rs",
                "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> String {\n        \"m\".into()\n    }\n}\n",
            ),
            (
                "src/run.rs",
                "use crate::{fold, merge};\nuse std::sync::Arc;\n\npub enum Run {\n    Nothing,\n    Fold(Option<u8>, Box<fold::Plan>),\n    \
                 Merge(Box<merge::Plan>),\n    Named { id: u64, plan: Arc<fold::Plan> },\n    Loose(Option<fold::Plan>),\n}\n\n\
                 pub struct Kept(pub fold::Plan, u8);\n\npub struct Held {\n    pub plan: fold::Plan,\n}\n",
            ),
            (
                "src/act.rs",
                "use crate::run::{Held, Kept, Run};\nuse crate::{fold, merge};\n\n\
                 pub fn handle_tuple(run: Run) -> String {\n    match run {\n        Run::Merge(plan) => String::new(),\n        \
                 Run::Fold(_, plan) => plan.told(),\n        _ => String::new(),\n    }\n}\n\n\
                 pub fn handle_named(run: &Run) -> String {\n    if let Run::Named { plan, .. } = run {\n        return plan.told();\n    }\n    \
                 String::new()\n}\n\n\
                 pub fn handle_renamed(run: &Run) -> String {\n    let Run::Named { plan: ref it, .. } = run else {\n        return String::new();\n    };\n    \
                 it.told()\n}\n\n\
                 pub fn handle_struct(kept: Kept) -> String {\n    let Kept(plan, _) = kept;\n    plan.told()\n}\n\n\
                 pub fn handle_held(all: Vec<Held>) -> Vec<String> {\n    all.iter().map(|Held { plan }| plan.told()).collect()\n}\n\n\
                 pub fn handle_deep(run: Option<Run>) -> String {\n    if let Some(Run::Fold(_, plan)) = run {\n        return plan.told();\n    }\n    \
                 String::new()\n}\n\n\
                 pub fn handle_other(run: Run) -> String {\n    match run {\n        Run::Fold(_, plan) => String::new(),\n        \
                 Run::Merge(plan) => plan.told(),\n        _ => String::new(),\n    }\n}\n\n\
                 pub fn handle_wrapped(run: Run) -> String {\n    match run {\n        Run::Loose(plan) => plan.told(),\n        \
                 _ => String::new(),\n    }\n}\n\n\
                 pub fn handle_pair(plan: fold::Plan) -> String {\n    let (plan, _) = made();\n    plan.told()\n}\n",
            ),
        ],
        &["handle_deep", "handle_held", "handle_named", "handle_renamed", "handle_struct", "handle_tuple"],
    );
}

/// A name taken out of a tuple is that value, not the method of the same name of the type the code
/// is in; and a parameter by `&mut` or in an `Arc` is the type it holds.
#[test]
fn rust_a_variable_out_of_a_tuple_is_no_method() {
    parts(
        "rust",
        "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n\
         (match_arm pattern: (match_pattern (string_literal) @path)) @door.arm\n",
        (
            "src/phone.rs",
            "pub struct Phone;\n\nimpl Phone {\n    pub fn answer(&self) -> String {\n        \"a\".into()\n    }\n\n    \
          pub fn write(&self, path: &str) -> String {\n        match path {\n            \"act\" => {\n                let (answer, more) = act();\n                \
          shown(answer)\n            }\n            _ => String::new(),\n        }\n    }\n}\n",
        ),
        &[(
            "src/use.rs",
            "use crate::phone::Phone;\n\npub fn handle_mut(p: &mut Phone) -> String {\n    p.answer()\n}\n\n\
             pub fn handle_arc<'a>(p: &'a Arc<Phone>) -> String {\n    p.answer()\n}\n\n\
             pub fn handle_vec(p: Vec<Phone>) -> String {\n    p.answer()\n}\n",
        )],
        &["handle_arc", "handle_mut"],
    );
}

#[test]
fn typescript_a_property_taken_out_of_a_typed_object_has_its_type() {
    parts(
        "typescript",
        "(function_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("src/plan.ts", "export class Plan {\n  told() {\n    return \"a\";\n  }\n}\n"),
        &[
            ("src/other.ts", "export class Other {\n  told() {\n    return \"o\";\n  }\n}\n"),
            (
                "src/props.ts",
                "import { Plan } from './plan';\nimport { Other } from './other';\n\nexport interface Props {\n  plan: Plan;\n  plans: Plan[];\n  either: Plan | Other;\n  other: Other;\n  \
                 loose: unknown;\n}\n",
            ),
            (
                "src/use.ts",
                "import { Props } from './props';\nimport { Plan } from './plan';\n\nexport function handleShort({ plan }: Props) {\n  return plan.told();\n}\n\n\
                 export function handleAList({ plans }: Props) {\n  return plans.told();\n}\n\nexport function handleAUnion({ either }: Props) {\n  return either.told();\n}\n\nexport function handleRenamed({ plan: it }: Props) {\n  return it.told();\n}\n\n\
                 export function handleInline({ p }: { p: Plan }) {\n  return p.told();\n}\n\n\
                 export function handleLater(props: Props) {\n  const { plan } = props;\n  return plan.told();\n}\n\n\
                 export function handleOther({ other }: Props) {\n  return other.told();\n}\n\n\
                 export function handleLoose({ loose }: Props) {\n  return loose.told();\n}\n",
            ),
        ],
        &["handleInline", "handleLater", "handleRenamed", "handleShort"],
    );
}

/// `case .fold(let plan)`: the value that is matched says which enum's `fold` it is.
#[test]
fn swift_a_variable_taken_out_of_a_case_has_its_type() {
    parts(
        "swift",
        "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("Sources/Plan.swift", "class Plan {\n    func told() -> String { \"a\" }\n}\n"),
        &[
            ("Sources/Other.swift", "class Other {\n    func told() -> String { \"o\" }\n}\n"),
            (
                "Sources/Run.swift",
                "enum Run {\n    case nothing\n    case fold(String, plan: Plan), merge(Other)\n\n    func handleSelf() -> String {\n        \
                 switch self {\n        case .fold(_, let plan):\n            return plan.told()\n        default:\n            return \"\"\n        }\n    }\n}\n\n\
                 enum Far {\n    case fold(String, Other)\n}\n",
            ),
            (
                "Sources/Use.swift",
                "class Use {\n    var run: Run\n\n    func handleEach(run: Run) -> String {\n        switch run {\n        \
                 case .fold(_, let plan):\n            return plan.told()\n        case .merge(let plan):\n            return \"\"\n        default:\n            return \"\"\n        }\n    }\n\n    \
                 func handleWhole(run: Run) -> String {\n        switch run {\n        case let .fold(_, plan):\n            return plan.told()\n        \
                 default:\n            return \"\"\n        }\n    }\n\n    \
                 func handleField() -> String {\n        switch self.run {\n        case .fold(_, let plan):\n            return plan.told()\n        \
                 default:\n            return \"\"\n        }\n    }\n\n    \
                 func handleOther(run: Run) -> String {\n        switch run {\n        case .merge(let plan):\n            return plan.told()\n        \
                 default:\n            return \"\"\n        }\n    }\n\n    \
                 func handleFar(run: Far) -> String {\n        switch run {\n        case .fold(_, let plan):\n            return plan.told()\n        }\n    }\n\n    \
                 func handleLoose() -> String {\n        switch made() {\n        case .fold(_, let plan):\n            return plan.told()\n        }\n    }\n}\n",
            ),
        ],
        &["Run.handleSelf", "Use.handleEach", "Use.handleField", "Use.handleWhole"],
    );
}

#[test]
fn kotlin_a_variable_taken_out_of_a_data_class_has_its_type() {
    parts(
        "kotlin",
        "(function_declaration (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("src/Plan.kt", "class Plan {\n    fun told(): String { return \"a\" }\n}\n"),
        &[
            ("src/Other.kt", "class Other {\n    fun told(): String { return \"o\" }\n}\n"),
            ("src/Fold.kt", "data class Fold(val other: Other, val plan: Plan)\n"),
            (
                "src/Use.kt",
                "class Use {\n    fun handleSecond(fold: Fold): String {\n        val (other, plan) = fold\n        return plan.told()\n    }\n\n    \
                 fun handleFirst(fold: Fold): String {\n        val (plan, other) = fold\n        return plan.told()\n    }\n\n    \
                 fun handleLoose(): String {\n        val (other, plan) = made()\n        return plan.told()\n    }\n}\n",
            ),
        ],
        &["Use.handleSecond"],
    );
}

#[test]
fn java_a_variable_bound_by_a_pattern_has_its_type() {
    parts(
        "java",
        "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("src/Plan.java", "class Plan {\n    String told() { return \"a\"; }\n}\n"),
        &[
            ("src/Other.java", "class Other {\n    String told() { return \"o\"; }\n}\n"),
            ("src/Fold.java", "record Fold(Plan plan, Other other) {}\n"),
            (
                "src/Use.java",
                "class Use {\n    String handleRecord(Object o) {\n        return switch (o) {\n            case Fold(Plan it, Other no) -> it.told();\n            \
                 default -> \"\";\n        };\n    }\n    String handleType(Object o) {\n        return switch (o) {\n            case Other it -> \"\";\n            \
                 case Plan it -> it.told();\n            default -> \"\";\n        };\n    }\n    \
                 boolean handleInstance(Object o) {\n        return o instanceof Plan it && it.told() != null;\n    }\n    \
                 String handleOther(Object o) {\n        return switch (o) {\n            case Plan it -> \"\";\n            case Other it -> it.told();\n            \
                 default -> \"\";\n        };\n    }\n}\n",
            ),
        ],
        &["Use.handleInstance", "Use.handleRecord", "Use.handleType"],
    );
}

#[test]
fn python_a_variable_taken_out_of_a_class_pattern_has_its_type() {
    parts(
        "python",
        "(function_definition name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("app/plan.py", "class Plan:\n    def told(self):\n        return \"a\"\n"),
        &[
            ("app/other.py", "class Other:\n    def told(self):\n        return \"o\"\n"),
            (
                "app/run.py",
                "from dataclasses import dataclass\nfrom app.plan import Plan\nfrom app.other import Other\n\n\n@dataclass\nclass Fold:\n    \
                 other: Other\n    plan: Plan\n",
            ),
            (
                "app/use.py",
                "from app.run import Fold\n\n\ndef handle_place(run):\n    match run:\n        case Fold(_, it):\n            return it.told()\n\n\n\
                 def handle_named(run):\n    match run:\n        case Fold(plan=it):\n            return it.told()\n\n\n\
                 def handle_other(run):\n    match run:\n        case Fold(it, _):\n            return it.told()\n\n\n\
                 def handle_loose(run):\n    match run:\n        case [it, _]:\n            return it.told()\n",
            ),
        ],
        &["handle_named", "handle_place"],
    );
}

/// `let plan = shop.plan()?`: the declaration of the call says what `plan` is, once it is out of
/// the `Result`; kept in one, or in anything else, it is not that.
#[test]
fn rust_a_variable_that_holds_what_a_call_returns_has_its_type() {
    parts(
        "rust",
        "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        (
            "src/fold.rs",
            "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> String {\n        \"a\".into()\n    }\n}\n",
        ),
        &[
            (
                "src/merge.rs",
                "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> String {\n        \"m\".into()\n    }\n}\n",
            ),
            (
                "src/shop.rs",
                r#"use crate::{fold, merge};

pub struct Shop;

impl Shop {
    pub fn open() -> Shop {
        Shop
    }
    pub fn plan(&self) -> Result<fold::Plan> {
        todo!()
    }
    pub fn merged(&self) -> Result<merge::Plan> {
        todo!()
    }
}
"#,
            ),
            (
                "src/made.rs",
                r#"use crate::shop::Shop;
use crate::{fold, merge};

pub fn plan() -> Result<Box<fold::Plan>, String> {
    todo!()
}
pub fn kept() -> &'static fold::Plan {
    todo!()
}
pub fn shop() -> Shop {
    Shop
}
pub fn pair() -> (fold::Plan, u8) {
    todo!()
}
pub fn all() -> Vec<fold::Plan> {
    todo!()
}
pub fn any<Plan>() -> Plan {
    todo!()
}
"#,
            ),
            (
                "src/remade.rs",
                "use crate::merge;\n\npub fn kept() -> &'static merge::Plan {\n    todo!()\n}\n",
            ),
            (
                "src/act.rs",
                r#"use crate::shop::Shop;
use crate::{fold, made, remade};

fn near() -> Option<fold::Plan> {
    None
}
pub fn handle_method(shop: &Shop) -> Result<String> {
    let plan = shop.plan()?;
    Ok(plan.told())
}
pub fn handle_path() -> String {
    let plan = made::kept();
    plan.told()
}
pub fn handle_unwrapped() -> String {
    let plan = made::plan().unwrap();
    plan.told()
}
pub fn handle_match() -> String {
    let plan = match made::plan() {
        Ok(plan) => plan,
        Err(_) => return String::new(),
    };
    plan.told()
}
pub fn handle_if_let() -> String {
    if let Ok(plan) = made::plan() {
        return plan.told();
    }
    String::new()
}
pub fn handle_let_else() -> String {
    let Some(plan) = near() else { return String::new() };
    plan.told()
}
pub fn handle_twice() -> Result<String> {
    let shop = made::shop();
    let plan = shop.plan().context("no plan")?;
    Ok(plan.told())
}
pub fn handle_static() -> Result<String> {
    let shop = Shop::open();
    let plan = shop.plan()?;
    Ok(plan.told())
}
pub fn handle_chain(shop: &Shop) -> Result<String> {
    Ok(shop.plan()?.told())
}
pub fn handle_a_chain(shop: &Shop) -> Result<String> {
    Ok(shop.merged()?.told())
}
pub fn handle_a_merged(shop: &Shop) -> Result<String> {
    let plan = shop.merged()?;
    Ok(plan.told())
}
pub fn handle_a_remade() -> String {
    let plan = remade::kept();
    plan.told()
}
pub fn handle_a_result() -> String {
    let plan = made::plan();
    plan.told()
}
pub fn handle_a_pair() -> String {
    let plan = made::pair();
    plan.told()
}
pub fn handle_a_list() -> String {
    let plan = made::all();
    plan.told()
}
pub fn handle_a_parameter() -> String {
    let plan = made::any();
    plan.told()
}
pub fn handle_a_stranger() -> String {
    let plan = elsewhere();
    plan.told()
}
"#,
            ),
        ],
        &[
            "handle_chain",
            "handle_if_let",
            "handle_let_else",
            "handle_match",
            "handle_method",
            "handle_path",
            "handle_static",
            "handle_twice",
            "handle_unwrapped",
        ],
    );
}

#[test]
fn typescript_a_variable_that_holds_what_a_call_returns_has_its_type() {
    parts(
        "typescript",
        "(function_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("src/plan.ts", "export class Plan {\n  told() {\n    return \"a\";\n  }\n}\n"),
        &[
            ("src/other.ts", "export class Other {\n  told() {\n    return \"o\";\n  }\n}\n"),
            (
                "src/shop.ts",
                r#"import { Plan } from './plan';
import { Other } from './other';

export class Shop {
  plan(): Plan {
    return new Plan();
  }
  async later(): Promise<Plan> {
    return new Plan();
  }
  other(): Other {
    return new Other();
  }
}

export function planned(): Plan {
  return new Plan();
}

export const arrow = (): Plan => new Plan();
"#,
            ),
            (
                "src/use.ts",
                r#"import { Shop, planned, arrow } from './shop';

export function handleMethod(shop: Shop) {
  const plan = shop.plan();
  return plan.told();
}

export async function handleLater(shop: Shop) {
  const plan = await shop.later();
  return plan.told();
}

export function handleBare() {
  const plan = planned();
  return plan.told();
}

export function handleArrow() {
  const plan = arrow();
  return plan.told();
}

export function handleAOther(shop: Shop) {
  const plan = shop.other();
  return plan.told();
}

export function handleAPromise(shop: Shop) {
  const plan = shop.later();
  return plan.told();
}

export function handleAStranger() {
  const plan = elsewhere();
  return plan.told();
}
"#,
            ),
        ],
        &["handleArrow", "handleBare", "handleLater", "handleMethod"],
    );
}

#[test]
fn kotlin_a_variable_that_holds_what_a_call_returns_has_its_type() {
    parts(
        "kotlin",
        "(function_declaration (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        (
            "src/Plan.kt",
            "package a\n\nclass Plan {\n    fun told(): String {\n        return \"a\"\n    }\n}\n",
        ),
        &[
            (
                "src/Other.kt",
                "package a\n\nclass Other {\n    fun told(): String {\n        return \"o\"\n    }\n}\n",
            ),
            (
                "src/Shop.kt",
                "package a\n\nclass Shop {\n    fun plan(): Plan? {\n        return Plan()\n    }\n\n    fun other(): Other = Other()\n}\n\nfun planned(): Plan = Plan()\n",
            ),
            (
                "src/Use.kt",
                r#"package a

fun handleMethod(shop: Shop): String {
    val plan = shop.plan()
    return plan.told()
}

fun handleBare(): String {
    val plan = planned()
    return plan.told()
}

fun handleAOther(shop: Shop): String {
    val plan = shop.other()
    return plan.told()
}

fun handleAStranger(): String {
    val plan = elsewhere()
    return plan.told()
}
"#,
            ),
        ],
        &["handleBare", "handleMethod"],
    );
}

#[test]
fn swift_a_variable_that_holds_what_a_call_returns_has_its_type() {
    parts(
        "swift",
        "(function_declaration name: (simple_identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("Plan.swift", "class Plan {\n    func told() -> String {\n        return \"a\"\n    }\n}\n"),
        &[
            ("Other.swift", "class Other {\n    func told() -> String {\n        return \"o\"\n    }\n}\n"),
            (
                "Shop.swift",
                "class Shop {\n    func plan() throws -> Plan {\n        return Plan()\n    }\n\n    func maybe() -> Plan? {\n        return nil\n    }\n\n    func other() -> Other {\n        return Other()\n    }\n}\n",
            ),
            (
                "Use.swift",
                r#"func handleMethod(shop: Shop) throws -> String {
    let plan = try shop.plan()
    return plan.told()
}

func handleIf(shop: Shop) -> String {
    if let plan = shop.maybe() {
        return plan.told()
    }
    return ""
}

func handleAOther(shop: Shop) -> String {
    let plan = shop.other()
    return plan.told()
}

func handleAStranger() -> String {
    let plan = elsewhere()
    return plan.told()
}
"#,
            ),
        ],
        &["handleIf", "handleMethod"],
    );
}

#[test]
fn java_a_variable_that_holds_what_a_call_returns_has_its_type() {
    parts(
        "java",
        "(method_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("src/Plan.java", "class Plan {\n    String told() {\n        return \"a\";\n    }\n}\n"),
        &[
            ("src/Other.java", "class Other {\n    String told() {\n        return \"o\";\n    }\n}\n"),
            (
                "src/Shop.java",
                "class Shop {\n    Plan plan() {\n        return new Plan();\n    }\n\n    Other other() {\n        return new Other();\n    }\n}\n",
            ),
            (
                "src/Use.java",
                r#"class Use {
    Plan near() {
        return new Plan();
    }

    String handleMethod(Shop shop) {
        var plan = shop.plan();
        return plan.told();
    }

    String handleNear() {
        var plan = near();
        return plan.told();
    }

    String handleAOther(Shop shop) {
        var plan = shop.other();
        return plan.told();
    }
}
"#,
            ),
        ],
        &["Use.handleMethod", "Use.handleNear"],
    );
}

#[test]
fn python_a_variable_that_holds_what_a_call_returns_has_its_type() {
    parts(
        "python",
        "(function_definition name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("app/plan.py", "class Plan:\n    def told(self):\n        return \"a\"\n"),
        &[
            ("app/other.py", "class Other:\n    def told(self):\n        return \"o\"\n"),
            (
                "app/shop.py",
                "from app.plan import Plan\nfrom app.other import Other\n\n\nclass Shop:\n    def plan(self) -> Plan:\n        return Plan()\n\n    def other(self) -> Other:\n        return Other()\n\n\ndef planned() -> Plan:\n    return Plan()\n",
            ),
            (
                "app/use.py",
                "from app.shop import Shop, planned\n\n\ndef handle_method(shop: Shop):\n    plan = shop.plan()\n    return plan.told()\n\n\ndef handle_bare():\n    plan = planned()\n    return plan.told()\n\n\ndef handle_a_other(shop: Shop):\n    plan = shop.other()\n    return plan.told()\n",
            ),
        ],
        &["handle_bare", "handle_method"],
    );
}

/// `println!("{}", told(a))`: what a macro is given is written as code is, and runs as it. A name in
/// a string, a field of the name and a call on something else are not the function.
#[test]
fn rust_a_call_inside_a_macro_is_a_call() {
    parts(
        "rust",
        "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        ("src/fold.rs", "pub fn told(a: u8) -> String {\n    \"a\".into()\n}\n"),
        &[
            (
                "src/plan.rs",
                "pub struct Other;\n\nimpl Other {\n    pub fn told(&self, a: u8) -> String {\n        \"o\".into()\n    }\n}\n",
            ),
            (
                "src/act.rs",
                r#"use crate::fold;
use crate::fold::told;
use crate::plan::Other;

pub fn handle_bare() {
    println!("{}", told(1));
}
pub fn handle_path() -> Vec<String> {
    vec![
        String::new(),
        fold::told(1),
    ]
}
pub fn handle_a_string() {
    println!("told(1) {}", 1);
}
pub fn handle_a_method(other: &Other) {
    println!("{}", other.told(1));
}
"#,
            ),
        ],
        &["handle_bare", "handle_path"],
    );
    parts(
        "rust",
        "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        (
            "src/fold.rs",
            "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> String {\n        \"a\".into()\n    }\n}\n",
        ),
        &[
            (
                "src/plan.rs",
                "pub struct Other;\n\nimpl Other {\n    pub fn told(&self) -> String {\n        \"o\".into()\n    }\n}\n",
            ),
            (
                "src/act.rs",
                r#"use crate::fold::Plan;
use crate::plan::Other;

pub struct Held {
    plan: Plan,
    other: Other,
}

impl Held {
    pub fn handle_field(&self) {
        println!("{}", self.plan.told());
    }
    pub fn handle_a_field(&self) {
        println!("{}", self.other.told());
    }
}

pub fn handle_method(plan: &Plan) {
    assert_eq!(plan.told(), "a");
}
pub fn handle_a_method(plan: &Plan, other: &Other) {
    println!("{plan} {}", other.told());
}
pub fn handle_a_value(plan: &Plan, other: &Other) {
    println!("{}", other.all(plan).told());
}
"#,
            ),
        ],
        &["Held.handle_field", "handle_method"],
    );
}

/// A loop's variable is what the list holds, not what the file makes elsewhere: where nothing types
/// it, no import of a class with such a method says it is one.
#[test]
fn rust_a_variable_nothing_types_is_not_what_the_file_makes() {
    parts(
        "rust",
        "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        (
            "src/fold.rs",
            "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> String {\n        \"a\".into()\n    }\n}\n",
        ),
        &[
            (
                "src/deed.rs",
                "pub struct Deed;\n\nimpl Deed {\n    pub fn told(&self) -> String {\n        \"d\".into()\n    }\n}\n",
            ),
            (
                "src/act.rs",
                r#"use crate::deed::Deed;
use crate::fold::Plan;

pub fn handle_made() -> String {
    let plan = Plan {};
    plan.told()
}
pub fn handle_a_loop(deeds: &[Deed]) {
    for deed in deeds.iter() {
        deed.told();
        println!("{}", deed.told());
    }
}
"#,
            ),
        ],
        &["handle_made"],
    );
}

/// An inline handler outside any function: of two classes of one name, the call is on the one that
/// what `shop.plan()` returns names, though this file imports neither.
#[test]
fn typescript_a_call_on_a_result_in_an_inline_handler_means_one_of_two_classes() {
    let shop = |of: &str| {
        format!(
            "import {{ Plan }} from '../{of}/plan';\n\nexport class Shop {{\n  plan(): Plan {{\n    return new Plan();\n  }}\n}}\n"
        )
    };
    let route = |path: &str, of: &str| {
        format!(
            "import {{ Shop }} from '../{of}/shop';\n\nconst shop = new Shop();\n\napp.get('/{path}', () => shop.plan().told());\n"
        )
    };
    let other = "export class Plan {\n  told() {\n    return \"o\";\n  }\n}\n";
    parts(
        "typescript",
        "(call_expression function: (member_expression object: (identifier) @_o (#eq? @_o \"app\"))\n  \
         arguments: (arguments . (string) @path)) @door.route\n",
        ("mine/plan.ts", "export class Plan {\n  told() {\n    return \"a\";\n  }\n}\n"),
        &[
            ("other/plan.ts", other),
            ("mine/shop.ts", &shop("mine")),
            ("other/shop.ts", &shop("other")),
            ("web/mine.ts", &route("mine", "mine")),
            ("api/other.ts", &route("other", "other")),
        ],
        &["ANY /mine"],
    );
}

/// `diagrams: diagrams::Held`: the module in front of a type is not the field or the parameter of
/// its name, whose type would make every `Held` that one.
#[test]
fn rust_a_module_in_front_of_a_type_is_no_value_of_its_name() {
    const HANDLERS: &str = "use crate::window::Main;\n\npub fn handleField(main: &Main) {}\n\n\
        pub fn handleParameter(diagrams: diagrams::Held) {}\n";
    check(&Program {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/people.rs", "struct Held {\n    a: u8,\n}\n"),
            ("src/window/diagrams.rs", "pub struct Held {\n    b: u8,\n}\n"),
            ("src/window/mod.rs", "mod diagrams;\n\npub struct Main {\n    diagrams: diagrams::Held,\n}\n"),
            ("src/api.rs", HANDLERS),
        ],
        after: &[("src/people.rs", "struct Held {\n    a: u16,\n}\n")],
        want: &[],
    });
}

/// A file that makes a `Page` of its own and imports the other's file holds no instance of the other.
#[test]
fn rust_a_type_the_file_declares_itself_is_not_the_imported_file_s() {
    check(&Program {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/dialog.rs", "pub struct Dialog;\n\npub struct Page {\n    up: u8,\n}\n"),
            (
                "src/hover.rs",
                "use crate::dialog::Dialog;\n\nstruct Page {\n    b: u8,\n}\n\nfn made() -> Page {\n    Page { b: 1 }\n}\n\n\
                 pub fn handleShut(all: Library) -> bool {\n    let state = all.first();\n    state.rest.up.is_some()\n}\n",
            ),
        ],
        after: &[("src/dialog.rs", "pub struct Dialog;\n\npub struct Page {\n    up: u16,\n}\n")],
        want: &[],
    });
}

/// Where a file does not say for certain what a name is, the walk goes on by the name as it finds it: a
/// door is lost only to a name that is known to be something else.
#[test]
fn rust_names_the_file_does_not_settle() {
    const FOLD: &str =
        "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) -> u8 {\n        1\n    }\n}\n";
    let doors = "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n";
    let method = "fn handle(x: &Plan) {\n    x.told();\n}\n";
    /// What it is, the files, the one that changes, and what in it becomes what.
    type Case = (&'static str, Vec<(&'static str, String)>, &'static str, (&'static str, &'static str));
    let cases: [Case; 7] = [
        (
            "a comment inside a `use`",
            vec![
                ("src/fold.rs", FOLD.into()),
                ("src/api.rs", format!("use crate::{{\n    // the plan, said\n    fold::Plan, /* and */\n}};\n\n{method}")),
            ],
            "src/fold.rs",
            ("1\n", "2\n"),
        ),
        (
            "a module that a macro declares",
            vec![
                ("src/lib.rs", "mod api;\ncfg_if! { if #[cfg(unix)] { mod fold; pub use fold::Plan; } }\n".into()),
                ("src/fold.rs", FOLD.into()),
                ("src/api.rs", format!("use crate::Plan;\n\n{method}")),
            ],
            "src/fold.rs",
            ("1\n", "2\n"),
        ),
        (
            "a crate whose code is beside its manifest",
            vec![
                ("parts/fold/Cargo.toml", "[package]\nname = \"fold\"\n\n[lib]\npath = \"lib.rs\"\n".into()),
                ("parts/fold/lib.rs", FOLD.into()),
                ("app/Cargo.toml", "[package]\nname = \"app\"\n".into()),
                ("app/src/lib.rs", format!("use fold::Plan;\n\n{method}")),
            ],
            "parts/fold/lib.rs",
            ("1\n", "2\n"),
        ),
        (
            "a type alias of the same name",
            vec![
                ("src/lib.rs", "mod api;\nmod fold;\nmod types;\n".into()),
                ("src/fold.rs", FOLD.into()),
                ("src/types.rs", "pub type Plan = crate::fold::Plan;\n".into()),
                ("src/api.rs", "use crate::types::*;\n\nfn handle(x: &Plan) {}\n".into()),
            ],
            "src/fold.rs",
            ("pub struct Plan;", "pub struct Plan(u8);"),
        ),
        (
            "a field of a variant beside a function of its name",
            vec![
                ("src/lib.rs", "mod api;\nmod ids;\n".into()),
                ("src/ids.rs", "pub fn id() -> u8 {\n    1\n}\n".into()),
                (
                    "src/api.rs",
                    "use crate::ids::*;\n\nenum Cmd {\n    Undo { id: String },\n}\n\nfn handle() {\n    id();\n}\n".into(),
                ),
            ],
            "src/ids.rs",
            ("1\n", "2\n"),
        ),
        (
            "a library's type, by the name of a new one in the next file",
            vec![
                ("src/lib.rs", "mod api;\nmod held;\n".into()),
                ("src/held.rs", "pub struct Window {\n    at: u8,\n}\n".into()),
                ("src/api.rs", "use gpui::Window;\n\nfn handle(x: &mut Window) {}\n".into()),
            ],
            "src/held.rs",
            ("pub struct Window {", "pub struct Window<'a> {"),
        ),
        (
            "a trait brought in for its methods alone",
            vec![
                ("src/lib.rs", "mod api;\nmod off;\n".into()),
                ("src/off.rs", "pub trait Off {\n    fn off(self);\n}\n".into()),
                ("src/api.rs", "use crate::off::Off as _;\n\nfn handle(x: Vec<_>) {}\n".into()),
            ],
            "src/off.rs",
            ("off(self)", "off(self, n: u8)"),
        ),
    ];
    let mut wrong = Vec::new();
    for (says, before, changed, (from, to)) in &cases {
        let before: Vec<(&str, &str)> = before.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let after = before.iter().find(|(p, _)| p == changed).unwrap().1.replace(from, to);
        let after = [(*changed, after.as_str())];
        let e = walk(&Program { lang: "rust", doors, before: &before, after: &after, want: &[] });
        let wanted = !says.starts_with("a trait") && !says.starts_with("a library");
        if e.doors.iter().any(|d| d.at == "handle") != wanted {
            wrong.push(*says);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// `pub use land::plan as land` in a file with a module of its own and beside a module `land`: any file
/// may write it by that name, and another `land` is not it.
#[test]
fn rust_a_name_handed_on_is_used_from_another_file() {
    check(&Program {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/lib.rs", "pub mod again;\npub mod api;\npub mod stack;\n"),
            ("src/stack/mod.rs", "pub mod land;\npub mod plan;\npub mod track;\n\npub use land::land;\n"),
            ("src/stack/land.rs", "pub fn plan() -> u8 {\n    1\n}\n\npub fn land() -> u8 {\n    3\n}\n"),
            ("src/stack/track.rs", "pub fn land() -> u8 {\n    4\n}\n"),
            (
                "src/stack/plan.rs",
                "pub use super::land::plan as land;\n\nmod tests {\n    use super::*;\n}\n",
            ),
            (
                "src/api.rs",
                "use crate::stack;\n\npub fn handleLand() {\n    let plan = stack::plan::land();\n}\n\n\
                 pub fn handleOther() {\n    let plan = stack::track::land();\n}\n\n\
                 pub fn handleDone() {\n    let plan = stack::land();\n}\n",
            ),
            (
                "src/again.rs",
                "use crate::stack::plan::land as put;\n\npub fn handleAgain() {\n    put();\n}\n",
            ),
        ],
        after: &[(
            "src/stack/land.rs",
            "pub fn plan() -> u8 {\n    2\n}\n\npub fn land() -> u8 {\n    3\n}\n",
        )],
        want: &["handleAgain", "handleLand"],
    });
}

/// A listener's `this` is what its context holds, not the type it is written in; where nothing says what
/// it is, it is the object the code runs on. A field is what the `struct` in another file says.
#[test]
fn rust_a_listener_s_this_is_what_its_context_holds() {
    check(&Program {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/main.rs", "mod api;\nmod window;\n"),
            (
                "src/window.rs",
                "pub struct Held;\n\nimpl Held {\n    pub fn told(&self) {\n        one();\n    }\n}\n\n\
                 pub struct Main {\n    pub held: Held,\n}\n\nimpl Main {\n    pub fn pick(&self) {\n        self.held.told();\n    }\n}\n",
            ),
            (
                "src/api.rs",
                "use crate::window::Main;\nuse gpui::Context;\n\npub struct Settings;\n\nimpl Settings {\n    pub fn pick(&self) {}\n\n    \
                 pub fn handlePane(cx: &mut Context<Main>) {\n        cx.listener(|this, _, _, cx| this.pick());\n    }\n\n    \
                 pub fn handleOwn(cx: &mut Context<Self>) {\n        cx.listener(|this, _, _, cx| this.pick());\n    }\n\n    \
                 pub fn handleField(cx: &mut Context<Main>) {\n        cx.listener(|this, _, _, cx| this.held.told());\n    }\n}\n\n\
                 pub fn handleTyped(this: &mut Main) {\n    this.pick();\n}\n\n\
                 impl Main {\n    pub fn handleHere(&self, all: &Library) {\n        all.each(|_, this| this.pick());\n    }\n\n    \
                 pub fn handleHeld(&self) {\n        self.held.told();\n    }\n}\n",
            ),
        ],
        after: &[(
            "src/window.rs",
            "pub struct Held;\n\nimpl Held {\n    pub fn told(&self) {\n        two();\n    }\n}\n\n\
             pub struct Main {\n    pub held: Held,\n}\n\nimpl Main {\n    pub fn pick(&self) {\n        self.held.told();\n    }\n}\n",
        )],
        want: &[
            "Settings.handleField",
            "Main.handleHeld",
            "Main.handleHere",
            "Settings.handlePane",
            "handleTyped",
        ],
    });
}

/// What a function is handed is said by the call it is given to and by no other: a library's method that
/// hands on something else (`map_err`, `update_global`) says nothing, nor does a loop over a list of as many as the
/// pattern has names. A `?` behind a whole `match` takes the value out of each branch.
#[test]
fn rust_a_variable_has_the_type_of_the_call_that_hands_it_on() {
    const FOLD: &str = "pub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) {\n        one();\n    }\n}\n\n\
        pub fn first() -> Result<Plan> {\n    todo!()\n}\n\npub fn second() -> Result<Plan> {\n    todo!()\n}\n\n\
        pub struct Shop;\n\nimpl Shop {\n    pub fn each(&self, f: impl Fn(&Plan)) -> Result<u8> {\n        todo!()\n    }\n}\n";
    check(&Program {
        lang: "rust",
        doors: "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[
            ("src/main.rs", "mod api;\nmod fold;\nmod loops;\nmod merge;\n"),
            ("src/fold.rs", FOLD),
            (
                "src/merge.rs",
                "use crate::fold;\n\npub struct Plan;\n\nimpl Plan {\n    pub fn told(&self) {}\n\n    \
                 pub fn handleNamesake(cx: &mut Context<fold::Plan>) {\n        cx.listener(|this, _| this.told());\n    }\n}\n",
            ),
            // It makes a `Plan`, which types no loop's variable.
            (
                "src/loops.rs",
                "use crate::fold::Plan;\n\nfn made() -> Plan {\n    Plan {}\n}\n\n\
                 pub fn handleLooped() {\n    for (n, x) in [(1, other()), (2, other())] {\n        x.told();\n    }\n}\n",
            ),
            (
                "src/api.rs",
                "use crate::fold::{self, Plan, Shop};\n\n\
                 \
                 pub fn handleEach(shop: &Shop) {\n    shop.each(|x| x.told());\n}\n\n\
                 pub fn handleChained(shop: &Shop) {\n    shop.each(|x| ()).map_err(|e| e.told());\n}\n\n\
                 pub fn handleHeld(held: Option<Plan>) {\n    held.map(|x| x.told());\n}\n\n\
                 pub fn handleFailed(held: Result<Plan>) {\n    held.inspect_err(|e| e.told());\n}\n\n\
                 pub fn handleOpened(n: u8) {\n    let x = match n {\n        0 => fold::first(),\n        _ => fold::second(),\n    }?;\n    x.told();\n}\n\n\
                 pub fn handleShut(n: u8) {\n    let x = match n {\n        0 => fold::first(),\n        _ => fold::second(),\n    };\n    x.told();\n}\n",
            ),
        ],
        after: &[("src/fold.rs", &FOLD.replace("one()", "two()"))],
        want: &["handleEach", "handleHeld", "handleOpened", "Plan.handleNamesake"],
    });
}

/// A `self` with a type written on it is still the object the code runs on.
#[test]
fn python_a_self_with_a_type_is_still_self() {
    check(&Program {
        lang: "python",
        doors: "(function_definition name: (identifier) @name (#match? @name \"^handle\")) @door.route\n",
        before: &[(
            "shop.py",
            "class Shop:\n    def save(self):\n        return 1\n\n    def handle(self: Self):\n        return self.save()\n",
        )],
        after: &[(
            "shop.py",
            "class Shop:\n    def save(self):\n        return 2\n\n    def handle(self: Self):\n        return self.save()\n",
        )],
        want: &["Shop.handle"],
    });
}

/// A member an enum gains reaches who takes the enum, and a key on the line of its object who uses that object.
#[test]
fn typescript_a_changed_member_is_its_enum_s_and_a_changed_key_its_object_s() {
    const DOORS: &str =
        "(function_declaration name: (identifier) @name (#match? @name \"^handle\")) @door.route\n";
    const STATUS: &str =
        "export enum Status {\n  Open,\n  Closed,\n}\n\nexport const check = make({ max: 5 });\n";
    let api = "import { Status, check } from './status';\n\n\
        export function handleList(status: Status) {\n  return find(status);\n}\n\n\
        export function handleCheck(body: Body) {\n  return check(body);\n}\n";
    for (after, want) in [
        (STATUS.replace("Closed,", "Closed,\n  Archived,"), &["handleList"]),
        (STATUS.replace("max: 5", "max: 6"), &["handleCheck"]),
    ] {
        check(&Program {
            lang: "typescript",
            doors: DOORS,
            before: &[("status.ts", STATUS), ("api.ts", api)],
            after: &[("status.ts", &after)],
            want,
        });
    }
}
