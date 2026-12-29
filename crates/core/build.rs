//! Carries the language packs (`packs/`) into the binary as bytes. Nothing here knows a language: every directory with
//! a `pack.toml` is one pack, and every file in it goes along under its own name, so adding a language is adding a
//! directory, not a line of Rust.
//!
//! `packs/inside/<name>/` is what puts a language in the app whole: its parser, packed, and its other files where no other
//! folder has them. Without that directory this builds as well (`docs/packs.md`, "Taking them out again"): a pack that
//! `packs/catalog.toml` names with `pack = "<dir>"` then goes along without its parser, which is downloaded. With the
//! `test-packs` feature it has it all the same, so the tests read every language offline.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

include!("build_release.rs");

fn main() {
    release();
    println!("cargo:rerun-if-changed=../../site/app-links.json");
    println!("cargo:rerun-if-env-changed=MURDOCK_SITE_URL");
    let links: serde_json::Value =
        serde_json::from_str(include_str!("../../site/app-links.json")).expect("site/app-links.json");
    let site = std::env::var("MURDOCK_SITE_URL").unwrap_or_default();
    let site = match site.trim() {
        "" => links["url"].as_str().expect("site address"),
        other => other,
    };
    println!("cargo:rustc-env=BUILT_SITE_URL={}", site.trim_end_matches('/'));
    println!("cargo:rustc-env=BUILT_OPEN={}", links["open"].as_str().expect("the page that opens a link"));
    println!("cargo:rustc-env=BUILT_ARTIFACTS={}", links["artifacts"].as_str().expect("artifacts guide"));
    println!("cargo:rustc-env=BUILT_AGENTS={}", links["agents"].as_str().expect("agents guide"));
    for (host, path) in links["stacks"].as_object().expect("stack guides") {
        println!(
            "cargo:rustc-env=BUILT_STACKS_{}={}",
            host.to_uppercase(),
            path.as_str().expect("guide path")
        );
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let root = Path::new(&manifest).join("../../packs");
    println!("cargo:rerun-if-changed={}", root.display());
    let text = std::fs::read_to_string(root.join("catalog.toml")).unwrap_or_default();
    let parsed: toml::Table = text.parse().expect("packs/catalog.toml is TOML");
    let fetched: Vec<String> = parsed
        .get("pack")
        .and_then(|p| p.as_array())
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("pack")?.as_str().map(str::to_string))
        .collect();
    let all = std::env::var_os("CARGO_FEATURE_TEST_PACKS").is_some();
    let carried = packs(&root, Some(&root.join("inside")), |name| all || !fetched.iter().any(|f| f == name));
    let without = packs(&root, None, |name| !fetched.iter().any(|f| f == name));
    let out = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).to_path_buf();
    std::fs::write(out.join("carried_packs.rs"), carried).expect("write carried_packs.rs");
    std::fs::write(out.join("carried_without_inside.rs"), without).expect("write carried_without_inside.rs");
    std::fs::write(
        out.join("shipped_frameworks.rs"),
        frameworks(&Path::new(&manifest).join("../../frameworks")),
    )
    .expect("write shipped_frameworks.rs");
    // Dependency specs (`deps/<name>.toml`, `intel::deps`): every file goes along by name.
    let deps = Path::new(&manifest).join("../../deps");
    println!("cargo:rerun-if-changed={}", deps.display());
    let mut bundled = String::from("&[\n");
    for spec in listed(&deps).into_iter().filter(|p| p.extension().is_some_and(|e| e == "toml")) {
        let base = spec.file_name().expect("file name").to_string_lossy().into_owned();
        let full = spec.canonicalize().expect("deps file");
        writeln!(bundled, "  ({base:?}, include_str!({:?})),", full.display().to_string()).unwrap();
    }
    bundled.push(']');
    std::fs::write(out.join("bundled_deps.rs"), bundled).expect("write bundled_deps.rs");
}

/// What a folder holds, in order; nothing where it is not there.
fn listed(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<_> =
        std::fs::read_dir(dir).map(|it| it.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    all.sort();
    all
}

/// Every pack that goes along: those of `root`, and those `inside` has. A parser that is not in there comes from the
/// pack's own directory where `keeps` says so of its name.
fn packs(root: &Path, inside: Option<&Path>, keeps: impl Fn(&str) -> bool) -> String {
    let name_of = |path: &Path| path.file_name().expect("a name").to_string_lossy().into_owned();
    let has = |dir: &PathBuf| dir.join("pack.toml").is_file();
    let mut names: BTreeSet<String> =
        listed(root).iter().filter(|dir| has(dir)).map(|dir| name_of(dir)).collect();
    names.extend(inside.into_iter().flat_map(listed).filter(|dir| dir.is_dir()).map(|dir| name_of(&dir)));
    let mut out = String::from("&[\n");
    for name in names {
        let packed = inside.map(|dir| dir.join(&name).join("parser.wasm.zst")).filter(|path| path.is_file());
        let mut folders =
            inside.into_iter().chain([root, &root.join("ours")]).map(|at| at.join(&name)).collect::<Vec<_>>();
        folders.retain(has);
        let folder =
            folders.first().unwrap_or_else(|| panic!("no folder of packs/ has the pack.toml of {name}"));
        let whole = Some(folder.join("parser.wasm")).filter(|path| path.is_file() && keeps(&name));
        let include = |how: &str, path: &Path| {
            println!("cargo:rerun-if-changed={}", path.display());
            format!("{how}!({:?})", path.canonicalize().expect("pack file").display().to_string())
        };
        let parser = match (packed, whole) {
            (Some(path), _) => format!("Some(Wasm::Packed({}))", include("include_bytes", &path)),
            (_, Some(path)) => format!("Some(Wasm::Whole({}))", include("include_bytes", &path)),
            _ => "None".to_string(),
        };
        writeln!(out, "  Carried {{ name: {name:?}, parser: {parser}, files: &[").unwrap();
        let mut files = listed(folder);
        files.retain(|f| f.extension().is_some_and(|e| e == "toml" || e == "scm"));
        for file in files {
            writeln!(out, "    ({:?}, {}),", name_of(&file), include("include_str", &file)).unwrap();
        }
        writeln!(out, "  ] }},").unwrap();
    }
    out.push(']');
    out
}

/// Murdock's framework packs (`frameworks/<name>/`), without their tests.
fn frameworks(root: &Path) -> String {
    println!("cargo:rerun-if-changed={}", root.display());
    let mut out = String::from("&[\n");
    for dir in listed(root).into_iter().filter(|d| d.join("framework.toml").is_file()) {
        writeln!(out, "  ({:?}, &[", dir.file_name().expect("pack name").to_string_lossy()).unwrap();
        for file in listed(&dir) {
            let base = file.file_name().expect("file name").to_string_lossy().into_owned();
            if base == "framework.toml" || base.ends_with(".scm") {
                let full = file.canonicalize().expect("pack file");
                writeln!(out, "    ({base:?}, include_bytes!({:?}) as &[u8]),", full.display().to_string())
                    .unwrap();
            }
        }
        out.push_str("  ]),\n");
    }
    out.push(']');
    out
}
