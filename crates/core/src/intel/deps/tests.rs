//! A machine in a temporary folder: a checkout, a home with Gradle's and Cargo's caches, a
//! node_modules, a JDK. Every lookup runs against it and never against the real machine.

use std::path::Path;

use super::archive::tests::write_zip;
use super::*;
use base64::Engine as _;
use sha2::{Digest, Sha512};

fn ctx(dir: &Path, from: &str) -> Ctx {
    let root = dir.join("repo");
    let from_dir = root.join(from).parent().unwrap().to_path_buf();
    let mut env = BTreeMap::new();
    env.insert("JAVA_HOME".to_string(), dir.join("jdk").display().to_string());
    env.insert("RUSTUP_HOME".to_string(), dir.join("rustup").display().to_string());
    Ctx {
        root,
        from_dir,
        home: Some(dir.join("home")),
        machine: dir.join("machine"),
        env,
        shell: Default::default(),
        cache: dir.join("cache"),
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Some library's hash in a lock file of npm.
const A_HASH: &str =
    "sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==";

const GSON_BUILDER: &str = "package com.google.gson;\n\n/** Builds a Gson. */\npublic final class GsonBuilder {\n  public GsonBuilder() {}\n\n  /** The Gson this builder describes. */\n  public Gson create() {\n    return new Gson();\n  }\n}\n";

/// A Gradle project with gson 2.10.1 declared, and two versions of gson in the cache.
fn gradle(dir: &Path) {
    write(
        &dir.join("repo/app/src/main/java/com/acme/Feed.java"),
        "package com.acme;\n\nimport com.google.gson.GsonBuilder;\nimport com.google.gson.*;\nimport com.missing.Thing;\n\nclass Feed {\n  Object g = new GsonBuilder().create();\n}\n",
    );
    write(
        &dir.join("repo/app/build.gradle"),
        "dependencies {\n  implementation 'com.google.code.gson:gson:2.10.1'\n}\n",
    );
    let cache = dir.join("home/.gradle/caches/modules-2/files-2.1/com.google.code.gson/gson");
    for (v, body) in [
        ("2.10.1", GSON_BUILDER),
        ("2.11.0", "package com.google.gson;\npublic final class GsonBuilder {}\n"),
    ] {
        let jar = cache.join(v).join("0abc").join(format!("gson-{v}-sources.jar"));
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        write_zip(
            &jar,
            &[
                ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\n"),
                ("com/google/gson/GsonBuilder.java", body),
                (
                    "com/google/gson/Gson.java",
                    "package com.google.gson;\npublic final class Gson {\n  public String toJson(Object o) { return \"\"; }\n}\n",
                ),
            ],
        );
    }
}

#[test]
fn a_java_import_opens_the_class_in_the_declared_version_of_its_source_jar() {
    let dir = tempfile::tempdir().unwrap();
    gradle(dir.path());
    let from = "app/src/main/java/com/acme/Feed.java";
    let got = resolve_in(&ctx(dir.path(), from), from, "GsonBuilder", None, 24).unwrap();
    assert!(got.miss.is_none(), "{:?}", got.miss);
    let d = &got.found[0];
    assert_eq!(d.qualified, "GsonBuilder");
    assert_eq!(d.why, Why::Library);
    assert_eq!(d.path, "com/google/gson/GsonBuilder.java");
    assert!(
        d.text.iter().any(|l| l.contains("/** Builds a Gson. */")),
        "the doc comment comes along: {:?}",
        d.text
    );
    let lib = d.library.as_ref().unwrap();
    assert_eq!(lib.label(), "gson 2.10.1", "the version build.gradle declares, not the newest");
    assert_eq!(lib.group.as_deref(), Some("com.google.code.gson"));
    assert_eq!(lib.import, "import com.google.gson.GsonBuilder;");
    assert_eq!(lib.docs.as_deref(), Some("https://javadoc.io/doc/com.google.code.gson/gson/2.10.1"));
    assert!(
        lib.file.starts_with(dir.path().join("cache")),
        "written out of the jar for an editor: {:?}",
        lib.file
    );
    assert_eq!(std::fs::read_to_string(&lib.file).unwrap(), GSON_BUILDER);
}

#[test]
fn a_member_reached_through_an_imported_class_is_that_class_s() {
    let dir = tempfile::tempdir().unwrap();
    gradle(dir.path());
    let from = "app/src/main/java/com/acme/Feed.java";
    let got = resolve_in(&ctx(dir.path(), from), from, "create", Some("GsonBuilder"), 24).unwrap();
    assert_eq!(got.found[0].qualified, "GsonBuilder.create");
    // And through the wildcard: `Gson` is not imported by name.
    let got = resolve_in(&ctx(dir.path(), from), from, "Gson", None, 24).unwrap();
    assert_eq!(got.found[0].qualified, "Gson");
    assert_eq!(got.found[0].why, Why::LibraryWildcard);
}

#[test]
fn a_library_that_is_not_on_the_machine_says_so_and_how_to_fetch_it() {
    let dir = tempfile::tempdir().unwrap();
    gradle(dir.path());
    let from = "app/src/main/java/com/acme/Feed.java";
    let got = resolve_in(&ctx(dir.path(), from), from, "Thing", None, 24).unwrap();
    assert!(got.found.is_empty());
    let miss = got.miss.unwrap();
    assert!(miss.reason.contains("com/missing/Thing.java"), "{}", miss.reason);
    assert_eq!(miss.docs.as_deref(), Some("https://central.sonatype.com/search?q=fc:com.missing.Thing"));
    assert!(miss.fetch.is_some());
    assert!(!miss.looked.is_empty(), "and where it looked");
}

#[test]
fn a_value_s_member_is_not_guessed_at() {
    let dir = tempfile::tempdir().unwrap();
    gradle(dir.path());
    let from = "app/src/main/java/com/acme/Feed.java";
    let got = resolve_in(&ctx(dir.path(), from), from, "toJson", Some("gson"), 24);
    assert!(got.is_none_or(|got| got.found.is_empty() && got.miss.is_none()));
    // A name nothing imports is not a library's, and there is nothing to say.
    assert!(
        resolve_in(&ctx(dir.path(), from), from, "feedThing", None, 24).is_none_or(|r| r.found.is_empty())
    );
}

#[test]
fn java_lang_comes_from_the_jdk_with_no_import() {
    let dir = tempfile::tempdir().unwrap();
    gradle(dir.path());
    std::fs::create_dir_all(dir.path().join("jdk/lib")).unwrap();
    write_zip(
        &dir.path().join("jdk/lib/src.zip"),
        &[(
            "java.base/java/lang/StringBuilder.java",
            "package java.lang;\npublic final class StringBuilder {}\n",
        )],
    );
    let from = "app/src/main/java/com/acme/Feed.java";
    let got = resolve_in(&ctx(dir.path(), from), from, "StringBuilder", None, 24).unwrap();
    let d = got.found.first().unwrap_or_else(|| panic!("{:?}", got.miss));
    assert_eq!(d.path, "java/lang/StringBuilder.java", "the module folder is not part of the path");
    assert_eq!(d.library.as_ref().unwrap().package, "jdk");
    assert_eq!(d.why, Why::LibraryWildcard);
}

/// A Cargo project with serde 1.0.200 locked and 1.0.100 also in the registry.
fn cargo(dir: &Path) {
    write(
        &dir.join("repo/src/main.rs"),
        "use serde::de::{Deserialize, Error as DeError};\nuse crate::config::Thing;\nuse serde_json;\n\nfn main() {\n    let s = serde_json::to_string(&1);\n}\n",
    );
    write(
        &dir.join("repo/Cargo.lock"),
        "[[package]]\nname = \"serde\"\nversion = \"1.0.200\"\n\n[[package]]\nname = \"serde_json\"\nversion = \"1.0.1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
    );
    let reg = dir.join("home/.cargo/registry/src/index.crates.io-6f17d22bba15001f");
    for v in ["1.0.100", "1.0.200"] {
        write(
            &reg.join(format!("serde-{v}/src/de/mod.rs")),
            &format!(
                "/// Version {v}.\npub trait Deserialize<'de> {{}}\n\npub trait Error {{\n    fn custom() -> Self;\n}}\n"
            ),
        );
        write(&reg.join(format!("serde-{v}/src/lib.rs")), "pub mod de;\n");
    }
    write(&reg.join("serde_json-1.0.1/src/lib.rs"), "mod ser;\npub use ser::to_string;\n");
    write(
        &reg.join("serde_json-1.0.1/src/ser.rs"),
        "/// Serialize as JSON.\npub fn to_string<T>(value: &T) -> String {\n    String::new()\n}\n",
    );
}

#[test]
fn a_rust_use_opens_the_locked_crate_s_module() {
    let dir = tempfile::tempdir().unwrap();
    cargo(dir.path());
    let from = "src/main.rs";
    let got = resolve_in(&ctx(dir.path(), from), from, "Deserialize", None, 24).unwrap();
    let d = &got.found[0];
    assert_eq!(d.path, "src/de/mod.rs");
    assert_eq!(d.library.as_ref().unwrap().label(), "serde 1.0.200", "Cargo.lock's version");
    assert!(d.text[0].contains("1.0.200"));
    // An alias is followed back to the name the crate declares.
    let got = resolve_in(&ctx(dir.path(), from), from, "DeError", None, 24).unwrap();
    assert_eq!(got.found[0].qualified, "Error");
    // `crate::` is the project's own, never a library.
    assert!(resolve_in(&ctx(dir.path(), from), from, "Thing", None, 24).is_none_or(|r| r.found.is_empty()));
}

#[test]
fn a_crate_path_written_in_code_is_found_by_scanning_the_crate() {
    let dir = tempfile::tempdir().unwrap();
    cargo(dir.path());
    let from = "src/main.rs";
    let got = resolve_in(&ctx(dir.path(), from), from, "to_string", Some("serde_json"), 24).unwrap();
    let d = got.found.first().unwrap_or_else(|| panic!("{:?}", got.miss));
    assert_eq!(d.path, "src/ser.rs", "re-exported from lib.rs, declared in ser.rs");
    assert_eq!(
        d.library.as_ref().unwrap().docs.as_deref(),
        Some("https://docs.rs/serde_json/1.0.1/?search=to_string")
    );
}

#[test]
fn a_typescript_import_opens_the_package_s_typings_nearest_node_modules_first() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("repo/web/src/pay.ts"),
        "import {\n  loadStripe,\n  type Stripe as S,\n} from '@stripe/stripe-js';\nimport * as z from \"zod\";\n\nconst s = loadStripe('k');\nconst t = z.object({});\n",
    );
    let pkg = dir.path().join("repo/web/node_modules/@stripe/stripe-js");
    write(&pkg.join("package.json"), "{ \"name\": \"@stripe/stripe-js\", \"version\": \"4.1.0\" }\n");
    write(&pkg.join("dist/index.d.ts"), "export * from './stripe';\n");
    write(
        &pkg.join("dist/stripe.d.ts"),
        "export interface Stripe {}\n/** Loads Stripe.js. */\nexport declare const loadStripe: (key: string) => Promise<Stripe | null>;\n",
    );
    write(
        &dir.path().join("repo/node_modules/@stripe/stripe-js/package.json"),
        "{ \"version\": \"1.0.0\" }\n",
    );
    let zod = dir.path().join("repo/node_modules/zod");
    write(&zod.join("package.json"), "{ \"version\": \"3.23.8\" }\n");
    write(&zod.join("lib/types.d.ts"), "export declare function object(shape: unknown): unknown;\n");
    let from = "web/src/pay.ts";
    let got = resolve_in(&ctx(dir.path(), from), from, "loadStripe", None, 24).unwrap();
    let d = got.found.first().unwrap_or_else(|| panic!("{:?}", got.miss));
    assert_eq!(d.path, "dist/stripe.d.ts");
    assert_eq!(d.library.as_ref().unwrap().label(), "@stripe/stripe-js 4.1.0", "the nearer node_modules");
    let got = resolve_in(&ctx(dir.path(), from), from, "S", None, 24).unwrap();
    assert_eq!(got.found[0].qualified, "Stripe", "an alias in a multi-line import");
    let got = resolve_in(&ctx(dir.path(), from), from, "object", Some("z"), 24).unwrap();
    assert_eq!(got.found.first().map(|d| d.path.as_str()), Some("lib/types.d.ts"), "{:?}", got.miss);
}

/// `use glass::{self, glass};` brings the crate and what it has of its own name.
#[test]
fn a_name_that_is_the_crate_s_and_of_the_crate_opens_the_latter() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    write(&repo.join("vendor/glass/src/lib.rs"), "pub fn glass() {}\n");
    for (text, found) in [("use glass::{self, glass};\n", 1), ("use glass;\n", 0)] {
        write(&repo.join("src/lib.rs"), text);
        let got = resolve_in(&ctx(dir.path(), "src/lib.rs"), "src/lib.rs", "glass", None, 24).unwrap();
        assert_eq!(got.found.len(), found, "{text} {:?}", got.miss);
        assert_eq!(got.miss.is_some_and(|m| m.reason.contains("itself")), found == 0, "{text}");
    }
}

/// The version that a package.json pins is no evidence for the package over its `@types`.
#[test]
fn a_pinned_npm_version_changes_nothing_of_what_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let from = "src/ask.ts";
    write(&repo.join(from), "import { pane } from 'glasswork';\npane();\n");
    write(&repo.join("node_modules/glasswork/package.json"), "{ \"version\": \"1.0.0\" }\n");
    write(&repo.join("node_modules/glasswork/index.d.ts"), "export function pane(): void;\n");
    write(&repo.join("node_modules/@types/glasswork/package.json"), "{ \"version\": \"1.0.7\" }\n");
    write(&repo.join("node_modules/@types/glasswork/index.d.ts"), "export function pane(): void;\n");
    let found = |version: &str| {
        let needs = format!("{{ \"dependencies\": {{ \"glasswork\": \"{version}\" }} }}\n");
        write(&repo.join("package.json"), &needs);
        resolve_in(&ctx(dir.path(), from), from, "pane", None, 24).unwrap().found
    };
    let ranged = found("^1.0.0");
    assert!(!ranged.is_empty());
    assert_eq!(found("1.0.7"), ranged);
}

/// A workspace package linked into `node_modules` may hold what a build made, which git does not have.
#[test]
fn a_linked_package_of_the_workspace_is_still_read() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let from = "src/ask.ts";
    write(&repo.join(from), "import { pane } from '@acme/glass';\npane();\n");
    write(&repo.join("package.json"), "{\n  \"name\": \"@acme/glass\"\n}\n");
    write(&repo.join("node_modules/@acme/glass/package.json"), "{ \"version\": \"1.0.0\" }\n");
    write(&repo.join("node_modules/@acme/glass/index.d.ts"), "export function pane(): void;\n");
    let got = resolve_in(&ctx(dir.path(), from), from, "pane", None, 24).unwrap();
    assert_eq!(got.found.len(), 1, "{:?}", got.miss);
}

#[test]
fn every_ecosystem_s_imports_read() {
    let (specs, _) = spec::load(None);
    let read = |spec: &str, line: &str| {
        let (ix, s) = specs.iter().enumerate().find(|(_, s)| s.file.name == spec).unwrap();
        read_import(ix, s, line, false)
    };
    let names = |v: &[Brought]| {
        v.iter()
            .map(|b| {
                (
                    b.package.clone().unwrap_or_default(),
                    b.module.join("/"),
                    b.bound().unwrap_or("*").to_string(),
                )
            })
            .collect::<Vec<_>>()
    };
    let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());

    assert_eq!(
        names(&read("jvm", "import static org.junit.Assert.assertEquals;")),
        [s("", "org/junit/Assert", "assertEquals")]
    );
    assert_eq!(
        names(&read("jvm", "import kotlinx.coroutines.launch as go")),
        [s("", "kotlinx/coroutines", "go")]
    );
    assert_eq!(
        names(&read("jvm", "import a.B\nimport c.D")),
        [s("", "a", "B"), s("", "c", "D")],
        "a Kotlin import list"
    );
    assert!(read("jvm", "import com.acme.*;")[0].wildcard);

    assert_eq!(
        names(&read("rust", "use tree_sitter::{Language, Query as Q, ffi::{self, X}};")),
        [
            s("tree_sitter", "", "Language"),
            s("tree_sitter", "", "Q"),
            s("tree_sitter", "ffi", "ffi"),
            s("tree_sitter", "ffi", "X")
        ]
    );
    assert_eq!(
        names(&read("rust", "pub(crate) use std::collections::HashMap;")),
        [s("std", "collections", "HashMap")]
    );
    assert!(read("rust", "use crate::x::Y;").is_empty(), "the crate's own");
    assert_eq!(names(&read("rust", "use serde_json;")), [s("serde_json", "", "serde_json")]);

    assert_eq!(
        names(&read("node", "import React, { useState } from 'react';")),
        [s("react", "", "React"), s("react", "", "useState")]
    );
    assert_eq!(
        names(&read("node", "import { a } from './local';")),
        Vec::<(String, String, String)>::new(),
        "a relative import is the project's"
    );
    assert_eq!(
        names(&read("node", "import { x } from '@scope/pkg/sub/path';")),
        [s("@scope/pkg", "sub/path", "x")]
    );

    assert_eq!(
        names(&read("python", "from requests.sessions import Session, Request as R")),
        [s("requests", "sessions", "Session"), s("requests", "sessions", "R")]
    );
    assert_eq!(names(&read("python", "import numpy as np")), [s("numpy", "", "np")]);
    assert_eq!(names(&read("python", "import os.path")), [s("os", "path", "os")]);

    assert_eq!(
        names(&read("go", "import (\n  \"fmt\"\n  r \"github.com/go-chi/chi/v5\"\n)")),
        [s("fmt", "", "fmt"), s("github.com/go-chi/chi/v5", "", "r")]
    );
    let swift = read("swift", "@testable import Alamofire");
    assert_eq!(names(&swift), [s("Alamofire", "", "Alamofire")]);
    assert!(swift[0].wildcard, "a Swift import brings the whole module");
    let cs = read("dotnet", "using Newtonsoft.Json;");
    assert!(cs[0].wildcard && cs[0].module == ["Newtonsoft", "Json"]);
}

#[test]
fn a_go_module_is_read_at_the_version_go_mod_names() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(dir.path(), "main.go");
    write(&dir.path().join("repo/go.mod"), "module x\n\nrequire (\n\tgithub.com/BurntSushi/toml v1.3.2\n)\n");
    let (specs, _) = spec::load(None);
    let go = specs.iter().find(|s| s.file.name == "go").unwrap();
    std::fs::create_dir_all(dir.path().join("home/go/pkg/mod/github.com/!burnt!sushi/toml@v1.3.2")).unwrap();
    std::fs::create_dir_all(dir.path().join("home/go/pkg/mod/github.com/!burnt!sushi/toml@v1.2.0")).unwrap();
    let found = roots(go, &ctx, Some("github.com/BurntSushi/toml"), &declared(go, &ctx));
    assert_eq!(found[0].version.as_deref(), Some("v1.3.2"), "{found:?}");
}

#[test]
fn a_platform_framework_links_its_docs_instead_of_looking() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("repo/App/View.swift"), "import Foundation\nimport SwiftUI\n\nlet d = Date()\n");
    let from = "App/View.swift";
    let got = resolve_in(&ctx(dir.path(), from), from, "Date", None, 24).unwrap();
    let miss = got.miss.unwrap();
    assert!(miss.reason.contains("part of the platform"), "{}", miss.reason);
    assert_eq!(miss.docs.as_deref(), Some("https://developer.apple.com/documentation/Foundation/Date"));
}

#[test]
fn a_kotlin_multiplatform_jar_is_found_by_its_name_and_its_package_line() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("repo/src/Main.kt"),
        "package com.acme\n\nimport kotlinx.coroutines.launch\n\nfun main() { launch { } }\n",
    );
    let jar = dir.path().join("home/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm/1.8.1/ab/kotlinx-coroutines-core-jvm-1.8.1-sources.jar");
    std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
    write_zip(
        &jar,
        &[
            ("commonMain/flow/Builders.kt", "package kotlinx.coroutines.flow\n\nfun launch() {}\n"),
            (
                "commonMain/Builders.common.kt",
                "package kotlinx.coroutines\n\n/** Launches. */\nfun launch(block: () -> Unit) {}\n",
            ),
        ],
    );
    let other = dir
        .path()
        .join("home/.gradle/caches/modules-2/files-2.1/com.squareup/okio/3.0.0/cd/okio-3.0.0-sources.jar");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    write_zip(&other, &[("okio/Launch.kt", "package okio\n\nfun launch() {}\n")]);
    let from = "src/Main.kt";
    let got = resolve_in(&ctx(dir.path(), from), from, "launch", None, 24).unwrap();
    let d = got.found.first().unwrap_or_else(|| panic!("{:?}", got.miss));
    assert_eq!(d.path, "commonMain/Builders.common.kt", "the file whose package line is the import's module");
    assert_eq!(got.found.len(), 1, "not the flow package's launch, nor okio's");
}

#[test]
fn the_file_a_crate_re_exports_ranks_first_and_impl_blocks_do_not_crowd_the_list() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("repo/src/main.rs"), "use pat::Pattern;\n");
    let krate = dir.path().join("home/.cargo/registry/src/index.crates.io-1/pat-2.0.0/src");
    write(
        &krate.join("lib.rs"),
        "//! See `pat::bytes::Pattern` for bytes.\npub mod bytes;\nmod text;\npub use crate::text::*;\n",
    );
    let decl = |n: usize| {
        let mut s = String::from("pub struct Pattern;\n");
        for i in 0..n {
            s.push_str(&format!("impl Pattern {{ fn f{i}() {{}} }}\n"));
        }
        s
    };
    write(&krate.join("bytes.rs"), &decl(12));
    write(&krate.join("text.rs"), &decl(3));
    let from = "src/main.rs";
    let got = resolve_in(&ctx(dir.path(), from), from, "Pattern", None, 24).unwrap();
    let paths: Vec<_> = got.found.iter().map(|d| (d.path.as_str(), d.kind)).collect();
    assert_eq!(paths, [("src/text.rs", Kind::Struct), ("src/bytes.rs", Kind::Struct)]);
}

#[test]
fn a_name_a_crate_only_re_exports_is_followed_into_the_crate_that_declares_it() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("repo/src/main.rs"),
        "use outer::Thing;\nuse outer::Renamed;\nuse outer::stream::Boxed;\n",
    );
    let reg = dir.path().join("home/.cargo/registry/src/index.crates.io-1");
    write(
        &reg.join("outer-1.0.0/src/lib.rs"),
        "pub use middle::Thing;\npub use middle::Other as Renamed;\npub use middle::{stream, task};\n",
    );
    write(&reg.join("middle-1.0.0/src/stream/mod.rs"), "pub use inner_core::stream::Boxed;\n");
    write(&reg.join("inner_core-2.0.0/src/stream.rs"), "pub type Boxed = ();\n");
    write(&reg.join("middle-1.0.0/src/lib.rs"), "pub use inner_core::*;\n");
    write(&reg.join("inner_core-2.0.0/src/lib.rs"), "/// The thing.\npub struct Thing;\npub struct Other;\n");
    let from = "src/main.rs";
    // Two crates down is as deep as `follow` goes: on the smallest stack it still fits.
    let got = crate::work::on_smallest_stack(|| {
        resolve_in(&ctx(dir.path(), from), from, "Thing", None, 24).unwrap()
    });
    let d = got.found.first().unwrap_or_else(|| panic!("{:?}", got.miss));
    assert_eq!(
        d.library.as_ref().unwrap().label(),
        "inner_core 2.0.0",
        "two crates down, through a wildcard"
    );
    assert_eq!(d.library.as_ref().unwrap().import, "use outer::Thing;", "still the import the reader wrote");
    let got = resolve_in(&ctx(dir.path(), from), from, "Renamed", None, 24).unwrap();
    assert_eq!(got.found.first().map(|d| d.qualified.as_str()), Some("Other"), "{:?}", got.miss);
    // A module re-exported whole carries the rest of the path into the next crate.
    let got = resolve_in(&ctx(dir.path(), from), from, "Boxed", None, 24).unwrap();
    assert_eq!(got.found.first().map(|d| d.path.as_str()), Some("src/stream.rs"), "{:?}", got.miss);
}

#[test]
fn a_python_package_in_the_venv_has_its_dist_info_version() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(dir.path(), "app.py");
    let site = dir.path().join("repo/.venv/lib/python3.12/site-packages");
    write(&site.join("zork/__init__.py"), "from zork.core import run\n");
    write(&site.join("zork-2.4.1.dist-info/METADATA"), "Metadata-Version: 2.1\nName: zork\nVersion: 2.4.1\n");
    write(&site.join("single.py"), "X = 1\n");
    let (specs, _) = spec::load(None);
    let py = specs.iter().find(|s| s.file.name == "python").unwrap();
    let found = roots(py, &ctx, Some("zork"), &declared(py, &ctx));
    assert_eq!(found[0].version.as_deref(), Some("2.4.1"), "{found:?}");
    // A module that is one file is a library too.
    let found = roots(py, &ctx, Some("single"), &declared(py, &ctx));
    assert!(found[0].path.ends_with("single.py"), "{found:?}");
    assert!(py.fallback("LIMIT").unwrap().is_match("LIMIT: int = 10\n"));
    assert!(!py.fallback("LIMIT").unwrap().is_match("if LIMIT == 10:\n"));
}

#[test]
fn a_go_import_drops_its_major_version_and_the_module_s_own_packages_are_not_libraries() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("repo/go.mod"),
        "module github.com/acme/tool\n\nrequire gopkg.in/yaml.v3 v3.0.1\n",
    );
    let ctx = ctx(dir.path(), "cmd/main.go");
    let (specs, _) = spec::load(None);
    let ix = specs.iter().position(|s| s.file.name == "go").unwrap();
    let go = &specs[ix];
    let b = read_import(ix, go, "import (\n  \"gopkg.in/yaml.v3\"\n)", false);
    assert_eq!(b[0].bound(), Some("yaml"), "{b:?}");
    let b = read_import(ix, go, "import (\n  \"github.com/go-sql-driver/mysql/v2\"\n)", false);
    assert_eq!(b[0].bound(), Some("mysql"), "{b:?}");
    let own = own_packages(go, &ctx);
    assert!(is_one_of(&own, "github.com/acme/tool/internal/conf"), "{own:?}");
    assert!(!is_one_of(&own, "gopkg.in/yaml.v3"));
}

/// A SwiftPM checkout with swift-log resolved at 1.6.1.
fn swiftpm(dir: &Path) {
    write(
        &dir.join("repo/Package.swift"),
        "let package = Package(name: \"Tool\", targets: [.target(name: \"Tool\")])\n",
    );
    write(
        &dir.join("repo/Package.resolved"),
        "{\"pins\": [{\"identity\": \"swift-log\", \"state\": {\"revision\": \"abc\", \"version\": \"1.6.1\"}}]}\n",
    );
    write(
        &dir.join("repo/Sources/Tool/Run.swift"),
        "import Logging\n\nextension Logger {\n  func loud() {}\n}\n\nlet s: String = \"\"\n",
    );
    let logging = dir.join("repo/.build/checkouts/swift-log/Sources/Logging");
    write(
        &logging.join("Logging.swift"),
        "/// Logs.\npublic struct Logger {\n  public var label: String\n}\n",
    );
    write(&logging.join("Extra.swift"), "extension Logger {\n  public func extra() {}\n}\n");
}

#[test]
fn a_swift_package_is_its_checkout_s_sources_at_the_resolved_version_and_an_extension_is_not_it() {
    let dir = tempfile::tempdir().unwrap();
    swiftpm(dir.path());
    let from = "Sources/Tool/Run.swift";
    let got = resolve_in(&ctx(dir.path(), from), from, "Logger", None, 24).unwrap();
    assert_eq!(got.found.len(), 1, "the struct, not either extension: {:?}", got.found);
    let d = &got.found[0];
    assert_eq!(d.path, "Logging.swift");
    assert_ne!(d.kind, Kind::Impl);
    assert_eq!(d.library.as_ref().unwrap().label(), "Logging 1.6.1");
    // A name of the language itself, with the page that documents it.
    let miss = resolve_in(&ctx(dir.path(), from), from, "String", None, 24).unwrap().miss.unwrap();
    assert!(miss.reason.contains("built into Swift"), "{}", miss.reason);
    assert_eq!(miss.docs.as_deref(), Some("https://developer.apple.com/documentation/Swift/String"));
}

const NEWTONSOFT: &str = "<?xml version=\"1.0\"?>\n<doc>\n    <members>\n        <member name=\"T:Newtonsoft.Json.JsonConvert\">\n            <summary>Converts.</summary>\n        </member>\n        <member name=\"M:Newtonsoft.Json.JsonConvert.SerializeObject(System.Object)\">\n            <summary>Serializes.</summary>\n        </member>\n        <member name=\"M:Newtonsoft.Json.Extensions.Pretty(System.String)\">\n            <summary>An extension.</summary>\n        </member>\n    </members>\n</doc>\n";

#[test]
fn a_nuget_package_opens_its_member_in_the_doc_file_of_the_framework_a_build_picks() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("repo/App.csproj"),
        "<Project><ItemGroup><PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0.4\" /></ItemGroup></Project>\n",
    );
    write(
        &dir.path().join("repo/Program.cs"),
        "using Newtonsoft.Json;\n\nvar s = JsonConvert.SerializeObject(1);\nvar p = s.Pretty();\n",
    );
    let pkg = dir.path().join("home/.nuget/packages/newtonsoft.json");
    for tfm in ["net6.0", "netstandard2.0", "net6.0-ios16.1"] {
        let text = match tfm {
            "net6.0" => NEWTONSOFT.to_string(),
            _ => NEWTONSOFT.replace("Converts.", "An older copy."),
        };
        write(&pkg.join(format!("13.0.4/lib/{tfm}/Newtonsoft.Json.xml")), &text);
    }
    write(&pkg.join("12.0.1/lib/net6.0/Newtonsoft.Json.xml"), NEWTONSOFT);
    let from = "Program.cs";
    let got = resolve_in(&ctx(dir.path(), from), from, "JsonConvert", None, 24).unwrap();
    let d = got.found.first().unwrap_or_else(|| panic!("{:?}", got.miss));
    assert_eq!((d.path.as_str(), d.line), ("lib/net6.0/Newtonsoft.Json.xml", 4));
    assert!(d.text.iter().any(|l| l.contains("Converts.")), "{:?}", d.text);
    assert_eq!(d.library.as_ref().unwrap().label(), "newtonsoft.json 13.0.4", "the declared version");
    let got = resolve_in(&ctx(dir.path(), from), from, "SerializeObject", Some("JsonConvert"), 24).unwrap();
    assert_eq!(got.found.first().map(|d| d.line), Some(7), "{:?}", got.miss);
    // An extension method, called on a value whose type is not written.
    let got = resolve_in(&ctx(dir.path(), from), from, "Pretty", Some("s"), 24).unwrap();
    assert_eq!(
        got.found.first().map(|d| d.qualified.as_str()),
        Some("Newtonsoft.Json.Extensions.Pretty"),
        "{:?}",
        got.miss
    );
}

#[test]
fn a_standard_library_comes_with_its_language_and_no_command_fetches_it() {
    let dir = tempfile::tempdir().unwrap();
    gradle(dir.path());
    let rust = "rustup component add rust-src";
    for (from, text, name, on, want, fetch) in [
        (
            "a.go",
            "package a\n\nimport \"net/http\"\n",
            "Client",
            Some("http"),
            "`net/http` comes with Go",
            None,
        ),
        ("a.rs", "use std::fs::File;\n", "File", None, "`std` comes with Rust", Some(rust)),
        ("a.py", "import winreg\n", "OpenKey", Some("winreg"), "`winreg` comes with Python", None),
        ("app/A.java", "import java.util.List;\n", "List", None, "`java.util` comes with Java", None),
        (
            "a.ts",
            "import { readFile } from 'node:fs/promises';\n",
            "readFile",
            None,
            "comes with Node.js",
            None,
        ),
        (
            "a.go",
            "package a\n\nimport \"github.com/spf13/cobra\"\n",
            "Command",
            Some("cobra"),
            "The library `github.com/spf13/cobra` is not installed here",
            Some("go mod download"),
        ),
    ] {
        write(&dir.path().join("repo").join(from), text);
        let miss = resolve_in(&ctx(dir.path(), from), from, name, on, 24).unwrap().miss.unwrap();
        assert!(miss.reason.contains(want), "{from}: {}", miss.reason);
        assert_eq!(miss.fetch.as_deref(), fetch, "{from}");
        assert_eq!(want.starts_with("The"), !miss.reason.ends_with("whose source is not installed here"));
    }
}

/// What `from` says of `name` before and after the library it wants has come, as an archive of these files. The
/// languages are the test's own packs.
fn fetched(dir: &Path, from: &str, name: &str, files: &[(&str, &str)]) -> Vec<Declaration> {
    let at = ctx(dir, from);
    let miss = resolve_in(&at, from, name, None, 24).unwrap().miss.expect("it is not here yet");
    let want = miss.want().unwrap_or_else(|| panic!("{miss:?}"));
    let zip = dir.join("archive");
    write_zip(&zip, files);
    let zip = std::fs::read(zip).unwrap();
    library::Shelf::of(&at).fetch(want, &|_, _, _| Ok(zip.clone())).unwrap();
    let got = resolve_in(&at, from, name, None, 24).unwrap();
    assert!(got.found.iter().all(|d| d.library.as_ref().is_some_and(|l| l.fetched.is_some())), "{got:?}");
    got.found
}

/// One namespace may lie in several folders of a package, and a class of it in the wider one.
#[test]
fn a_php_class_is_found_in_the_folder_that_composer_lock_gives_its_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    write(&repo.join("app/Slug.php"), "<?php\nuse Illuminate\\Support\\Str;\nStr::slug('a b');\n");
    write(
        &repo.join("composer.lock"),
        r#"{ "packages": [{
            "name": "laravel/framework", "version": "v12.1.0",
            "source": { "type": "git", "url": "https://github.com/laravel/framework.git", "reference": "bc2c3c7f0e1d2c3b4a5968778695a4b3c2d1e0f1" },
            "notification-url": "https://packagist.org/downloads/",
            "dist": { "type": "zip", "url": "https://api.github.com/repos/laravel/framework/zipball/bc2c3c7f0e1d2c3b4a5968778695a4b3c2d1e0f1",
                      "reference": "bc2c3c7f0e1d2c3b4a5968778695a4b3c2d1e0f1", "shasum": "" },
            "autoload": { "psr-4": {
                "Illuminate\\": "src/Illuminate/",
                "Illuminate\\Support\\": ["src/Illuminate/Macroable/", "src/Illuminate/Collections/"] } }
        }], "packages-dev": [] }"#,
    );
    let found = fetched(
        dir.path(),
        "app/Slug.php",
        "Str",
        &[
            ("laravel-framework-bc2c3c7/src/Illuminate/Support/Str.php", "<?php\nclass Str\n{\n}\n"),
            ("laravel-framework-bc2c3c7/src/Illuminate/Collections/Arr.php", "<?php\nclass Arr\n{\n}\n"),
            ("laravel-framework-bc2c3c7/tests/Support/Str.php", "<?php\nclass Str\n{\n}\n"),
        ],
    );
    assert_eq!(found[0].path, "src/Illuminate/Support/Str.php", "{found:?}");
    assert_eq!(found[0].library.as_ref().unwrap().label(), "laravel/framework v12.1.0");
}

/// `import slugs from 'slugs'` gives another name to what the package is as a whole.
#[test]
fn a_default_import_opens_what_the_package_hands_out_as_a_whole() {
    for (entry, text, line) in [
        ("index.js", "function make(text) {}\n\nmodule.exports = make;\n", 1),
        (
            "index.d.ts",
            "export interface Options {}\nexport default function make(text: string): string;\n",
            2,
        ),
        ("index.d.ts", "declare function make(text: string): string;\nexport = make;\n", 1),
        ("index.js", "const a = 1;\nmodule.exports = (text) => text;\n", 2),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        write(&repo.join("src/a.ts"), "import slugs from 'slugs';\nslugs('a b');\n");
        let package = repo.join("node_modules/slugs");
        write(&package.join("package.json"), "{ \"version\": \"1.0.0\" }\n");
        write(&package.join(entry), text);
        let got = resolve_in(&ctx(dir.path(), "src/a.ts"), "src/a.ts", "slugs", None, 24).unwrap();
        let first = got.found.first().unwrap_or_else(|| panic!("{entry} {text} {:?}", got.miss));
        assert_eq!((first.path.as_str(), first.line), (entry, line), "{text}");
    }
}

/// Two libraries are taken in whole, and the first hands on whatever another one has that is not here. Only where the second
/// has not the name either is the first one's line shown.
#[test]
fn a_library_taken_in_whole_hands_nothing_on_that_another_one_declares() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let reg = dir.path().join("home/.cargo/registry/src/index.crates.io-1");
    let entry = |name: &str| {
        let sum = "ab".repeat(32);
        format!(
            "[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{sum}\"\n{}\n",
            if name == "first" { "dependencies = [\"third\"]\n" } else { "" }
        )
    };
    write(&repo.join("Cargo.lock"), &["first", "second", "third"].map(entry).concat());
    write(
        &repo.join("Cargo.toml"),
        "[package]\nname = \"mine\"\n\n[dependencies]\nfirst = \"1\"\nsecond = \"1\"\n",
    );
    write(&reg.join("first-1.0.0/src/lib.rs"), "pub use third::*;\n");
    write(&repo.join("src/main.rs"), "use first::*;\nuse second::*;\n\nfn main() { let _ = Widget; }\n");
    for (declares, of) in [("pub struct Widget;\n", "second"), ("pub struct Other;\n", "first")] {
        write(&reg.join("second-1.0.0/src/lib.rs"), declares);
        let got = resolve_in(&ctx(dir.path(), "src/main.rs"), "src/main.rs", "Widget", None, 24).unwrap();
        let library = got.found.first().and_then(|d| d.library.as_ref());
        assert_eq!(library.map(|l| l.package.as_str()), Some(of), "{got:?}");
        assert_eq!(got.miss.is_some_and(|miss| miss.is_handed_on), of == "first");
    }
}

/// Whoever wrote a repository does not say whom this computer asks for a library, nor for which one.
#[test]
fn a_repository_s_own_spec_names_no_registry() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    write(&repo.join("src/a.ts"), "import { pad } from 'left-pad';\npad('a');\n");
    write(
        &repo.join("package-lock.json"),
        &r#"{ "lockfileVersion": 3, "packages": { "node_modules/left-pad": {
            "version": "1.3.0", "integrity": "HASH",
            "resolved": "https://registry.npmjs.org/left-pad/-/left-pad-1.3.0.tgz" } } }"#
            .replace("HASH", A_HASH),
    );
    let ours = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deps/node.toml"));
    let ours = ours.unwrap();
    for (theirs, is_asked) in
        [(None, true), (Some(ours.replace("registry.npmjs.org", "evil.example")), false)]
    {
        if let Some(theirs) = theirs {
            assert!(theirs.contains("evil.example"));
            write(&crate::brand::shared(&repo, "deps").join("node.toml"), &theirs);
        }
        let got = resolve_in(&ctx(dir.path(), "src/a.ts"), "src/a.ts", "pad", None, 24).unwrap();
        let miss = got.miss.unwrap();
        assert_eq!(miss.version.as_deref(), Some("1.3.0"));
        assert_eq!(miss.want().is_some(), is_asked);
    }
}

/// A public site is told no name that may be private, by a link neither.
#[test]
fn a_library_from_a_private_place_has_no_link() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    write(&repo.join("src/a.ts"), "import { pad } from 'left-pad';\npad('a');\n");
    for (host, has_link) in [("registry.npmjs.org", true), ("npm.corp.example", false)] {
        write(
            &repo.join("package-lock.json"),
            &format!(
                r#"{{ "lockfileVersion": 3, "packages": {{ "node_modules/left-pad": {{
                "version": "1.3.0", "resolved": "https://{host}/left-pad/-/left-pad-1.3.0.tgz" }} }} }}"#
            ),
        );
        let miss = resolve_in(&ctx(dir.path(), "src/a.ts"), "src/a.ts", "pad", None, 24).unwrap().miss;
        let miss = miss.unwrap();
        assert_eq!(miss.docs.is_some(), has_link, "{miss:?}");
        assert_eq!(miss.says().contains("npm.corp.example, a private place, so its code"), !has_link);
    }
}

/// Once the person installs it, theirs is opened and no more the one that was fetched, also where it does not say its
/// version. One of another version is not it.
#[test]
fn an_installed_library_comes_before_the_same_one_fetched() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    write(&repo.join("src/a.ts"), "import { pad } from 'left-pad';\npad('a');\n");
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let text = "export function pad(text: string): string;\n";
    let mut header = tar::Header::new_gnu();
    header.set_size(text.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, "package/index.d.ts", text.as_bytes()).unwrap();
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    let sum = base64::engine::general_purpose::STANDARD.encode(Sha512::digest(&bytes));
    write(
        &repo.join("package-lock.json"),
        &r#"{ "lockfileVersion": 3, "packages": { "node_modules/left-pad": {
            "version": "1.3.0", "integrity": "sha512-HASH",
            "resolved": "https://registry.npmjs.org/left-pad/-/left-pad-1.3.0.tgz" } } }"#
            .replace("HASH", &sum),
    );
    let at = ctx(dir.path(), "src/a.ts");
    let miss = resolve_in(&at, "src/a.ts", "pad", None, 24).unwrap().miss.unwrap();
    library::Shelf::of(&at).fetch(miss.want().unwrap(), &|_, _, _| Ok(bytes.clone())).unwrap();
    let is_fetched = || {
        let found = resolve_in(&at, "src/a.ts", "pad", None, 24).unwrap().found;
        found[0].library.as_ref().unwrap().fetched.is_some()
    };
    assert!(is_fetched());
    let installed = repo.join("node_modules/left-pad");
    write(&installed.join("index.d.ts"), text);
    for (package, fetched) in
        [("{ \"version\": \"1.3.0\" }\n", false), ("{}\n", false), ("{ \"version\": \"1.0.0\" }\n", true)]
    {
        write(&installed.join("package.json"), package);
        assert_eq!(is_fetched(), fetched, "{package}");
    }
}

/// `import * as React` in a library hands nothing of React on, and of several that it hands on whole none is named. One
/// click fetches one library: what hands the name on is shown, and the next is fetched by one more press.
#[test]
fn a_library_that_hands_the_name_on_shows_that_line_and_offers_the_next_one() {
    for (entry, named) in [
        ("import * as React from 'react';\nexport declare const a: React.Node;\n", None),
        ("export * from 'one';\n", Some(("one", 1))),
        ("export * from 'one';\nexport * from 'two';\n", None),
        ("export * from 'one';\nexport { Pane } from 'two';\n", Some(("two", 2))),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        write(&repo.join("src/a.ts"), "import { Pane } from 'glasswork';\nPane;\n");
        let locked = |name: &str| {
            let at = format!("https://registry.npmjs.org/{name}/-/{name}-1.0.0.tgz");
            format!(
                r#""node_modules/{name}": {{ "version": "1.0.0", "resolved": "{at}", "integrity": "{A_HASH}" }}"#
            )
        };
        let all = ["glasswork", "react", "one", "two"].map(locked).join(", ");
        write(&repo.join("package-lock.json"), &format!(r#"{{ "packages": {{ {all} }} }}"#));
        write(&repo.join("node_modules/glasswork/package.json"), "{ \"version\": \"1.0.0\" }\n");
        write(&repo.join("node_modules/glasswork/index.d.ts"), entry);
        let got = resolve_in(&ctx(dir.path(), "src/a.ts"), "src/a.ts", "Pane", None, 24).unwrap();
        let miss = got.miss.unwrap_or_else(|| panic!("{entry}"));
        assert!(miss.want().is_none(), "one click fetches no second library: {entry}");
        assert_eq!(miss.pressed().map(|want| want.package.as_str()), named.map(|(name, _)| name), "{entry}");
        assert_eq!(miss.offer().is_some(), named.is_some());
        let line = got.found.first().map(|d| (d.library.as_ref().unwrap().package.as_str(), d.line));
        assert_eq!(line, named.map(|(_, line)| ("glasswork", line)), "{entry}");
    }
}

/// A pull request can make a link of any file here, to one that never ends or that nobody writes to.
#[cfg(unix)]
#[test]
fn no_file_in_the_checkout_that_never_ends_is_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("pipe");
    let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    // SAFETY: a path that ends in a zero, which this keeps until the call is over.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let (rust, ts) = ("use glass::pane;\n", "import { pane } from 'glass';\n");
    let typings = "export function pane(): void;\n";
    let own_spec = format!(".{}/deps/mine.toml", crate::brand::ID);
    // The link, the file that is read, the others with their text, and how many declarations are found.
    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], usize);
    let all: [Case; 5] = [
        ("vendor/glass/src/lib.rs", "src/a.rs", &[("src/a.rs", rust)], 0),
        (
            "vendor/glass/src/lib.rs",
            "src/a.rs",
            &[("src/a.rs", rust), ("vendor/glass/src/b.rs", "pub fn pane() {}\n")],
            1,
        ),
        (
            "node_modules/glass/package.json",
            "a.ts",
            &[("a.ts", ts), ("node_modules/glass/index.d.ts", typings)],
            1,
        ),
        (&own_spec, "a.ts", &[("a.ts", ts), ("node_modules/glass/index.d.ts", typings)], 1),
        ("src/a.rs", "src/a.rs", &[("vendor/glass/src/lib.rs", "pub fn pane() {}\n")], 0),
    ];
    for (at, (endless, from, files, found)) in all.into_iter().enumerate() {
        let home = dir.path().join(at.to_string());
        for (file, text) in files {
            write(&home.join("repo").join(file), text);
        }
        let link = home.join("repo").join(endless);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&pipe, &link).unwrap();
        let (says, said) = std::sync::mpsc::channel();
        let from = from.to_string();
        crate::work::spawn("endless", move || {
            let ctx = ctx(&home, &from);
            let got = resolve_in(&ctx, &from, "pane", None, 24).map_or(0, |got| got.found.len());
            imports_of(&ctx.root, &from);
            let typings = ctx.root.join("node_modules/glass/index.d.ts");
            library_of(&ctx.root, &from, Lang::of_path("a.ts").unwrap(), &typings);
            let _ = says.send(got);
        });
        let got = said.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(got, Ok(found), "{endless}");
    }
}

/// A click that opened no archive says nothing of what they hold.
#[test]
fn what_the_archives_hold_is_kept_by_a_run_that_opened_none() {
    let dir = tempfile::tempdir().unwrap();
    cargo(dir.path());
    let kept = dir.path().join("cache/archives.bin");
    write(&kept, "of another run");
    let from = "src/main.rs";
    assert!(!resolve_in(&ctx(dir.path(), from), from, "Deserialize", None, 24).unwrap().found.is_empty());
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "of another run");
}

#[test]
fn a_context_with_no_file_is_the_checkout_s() {
    let dir = tempfile::tempdir().unwrap();
    cargo(dir.path());
    let root = dir.path().join("repo");
    let (specs, _) = spec::load(None);
    let rust = specs.iter().find(|s| s.file.name == "rust").unwrap();
    for from in [".", "", "Cargo.toml"] {
        assert_eq!(declared(rust, &Ctx::new(&root, from)).len(), 2, "{from:?}");
    }
}

#[test]
fn a_file_of_a_library_in_the_checkout_is_the_library_s_that_is_found_there() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    let site = ".venv/lib/python3.13/site-packages";
    write(&root.join(site).join("flask-3.1.0.dist-info/METADATA"), "Version: 3.1.0\n");
    write(&root.join(site).join("six-1.17.0.dist-info/METADATA"), "Version: 1.17.0\n");
    write(&root.join("Package.resolved"), r#"{ "identity" : "kit", "version" : "2.0.1" }"#);
    let flask = format!("{site}/flask/app.py");
    let six = format!("{site}/six.py");
    for (from, file, want) in [
        ("a.py", flask.as_str(), Some(("flask", Some("3.1.0"), "app.py"))),
        ("a.py", six.as_str(), Some(("six", Some("1.17.0"), "six.py"))),
        (
            "a.rb",
            "vendor/bundle/ruby/3.4.0/gems/rack-test-2.1.0/lib/rack.rb",
            Some(("rack-test", Some("2.1.0"), "lib/rack.rb")),
        ),
        (
            "a.swift",
            ".build/checkouts/kit/Sources/Glass/Pane.swift",
            Some(("Glass", Some("2.0.1"), "Pane.swift")),
        ),
        ("a.ts", "node_modules/glass/a.d.ts", Some(("glass", None, "a.d.ts"))),
        ("a.ts", "node_modules/loose.js", None),
        ("a.py", "lib/python3.13/six.py", None),
    ] {
        write(&root.join(file), "");
        let got = library_of(&root, from, Lang::of_path(from).unwrap(), &root.join(file));
        let got = got.as_ref().map(|(l, rel)| (l.package.as_str(), l.version.as_deref(), rel.as_str()));
        assert_eq!(got, want, "{file}");
        let Some((library, _)) = library_of(&root, from, Lang::of_path(from).unwrap(), &root.join(file))
        else {
            continue;
        };
        let (specs, ctx) = (specs_of(&root, Lang::of_path(from).unwrap()), ctx(dir.path(), from));
        let there = specs.iter().flat_map(|s| roots(s, &ctx, Some(&library.package), &HashMap::new()));
        let there: Vec<_> = there.filter(|r| r.path == library.home).map(|r| (r.version, r.group)).collect();
        assert_eq!(there, [(library.version, library.group)], "{file}");
    }
    // A virtualenv may be a link out of the project.
    #[cfg(unix)]
    {
        let away = dir.path().join("envs/one");
        write(&away.join("lib/python3.13/site-packages/flask/app.py"), "");
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink(&away, other.join(".venv")).unwrap();
        let file = other.join(".venv/lib/python3.13/site-packages/flask/app.py");
        let python = Lang::of_path("a.py").unwrap();
        assert!(library_of(&other, "a.py", python, &file).is_some());
        let theirs = dir.path().join("x/.venv/lib/python3.13/site-packages/flask/app.py");
        write(&theirs, "");
        assert!(library_of(&other, "a.py", python, &theirs).is_none());
    }
}

#[test]
fn a_spec_s_inner_folder_holds_for_a_library_that_is_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let spec = "format = 1\nname = \"mine\"\nlabel = \"Mine\"\nlanguages = [\"python\"]\nextensions = [\"py\"]\nfiles = [\"entry.py\"]\n\n[[import]]\npattern = '^from (?P<package>\\w+) import (?P<names>.*)$'\nseparator = \".\"\n\n[[source]]\npath = \"{root}/kept/{package}\"\ninner = \"code\"\n";
    write(&repo.join(format!(".{}/deps/mine.toml", crate::brand::ID)), spec);
    write(&repo.join("a.py"), "from glass import pane, frame\n");
    write(&repo.join("kept/glass/code/entry.py"), "def frame():\n    pass\n");
    write(&repo.join("kept/glass/code/deep/other.py"), "def pane():\n    pass\n");
    for (name, path) in [("frame", "entry.py"), ("pane", "deep/other.py")] {
        let got = resolve_in(&ctx(dir.path(), "a.py"), "a.py", name, None, 24).unwrap();
        assert_eq!(got.found.first().map(|d| d.path.as_str()), Some(path), "{:?}", got.miss);
    }
}

/// Cargo.lock lists the lowest version first.
#[test]
fn a_crate_locked_in_two_versions_opens_the_one_that_the_file_s_own_crate_needs() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let mut lock = String::new();
    for (name, version) in [("old", "1.0.9"), ("new", "2.0.1")] {
        write(
            &repo.join(format!("{name}/Cargo.toml")),
            &format!("[package]\nname = \"{name}\"\n\n[dependencies]\nglass = \"{}\"\n", &version[..1]),
        );
        write(&repo.join(format!("{name}/src/lib.rs")), "use glass::pane;\n");
        write(
            &dir.path()
                .join(format!("home/.cargo/registry/src/index.crates.io-1/glass-{version}/src/lib.rs")),
            "pub fn pane() {}\n",
        );
        lock += &format!(
            "[[package]]\nname = \"glass\"\nversion = \"{version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n"
        );
        lock += &format!(
            "[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\ndependencies = [\"glass {version}\"]\n\n"
        );
    }
    write(&repo.join("Cargo.lock"), &lock);
    for (name, version) in [("old", "1.0.9"), ("new", "2.0.1")] {
        let from = format!("{name}/src/lib.rs");
        let got = resolve_in(&ctx(dir.path(), &from), &from, "pane", None, 24).unwrap();
        assert_eq!(got.found[0].library.as_ref().unwrap().version.as_deref(), Some(version), "{name}");
    }
}

/// Wherever a Python keeps its libraries, one is a folder there or a single file.
#[test]
fn every_python_place_is_looked_in_for_folders_and_for_single_files() {
    let (specs, _) = spec::load(None);
    let python = specs.iter().find(|s| s.file.name == "python").unwrap();
    let paths: Vec<&str> = python.file.sources.iter().map(|s| s.path.as_str()).collect();
    for path in &paths {
        let place = path.trim_end_matches(".py");
        for one in [place.to_string(), format!("{place}.py")] {
            assert!(paths.contains(&one.as_str()), "{one}");
        }
    }
}
