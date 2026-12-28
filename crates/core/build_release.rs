/// What a released build carries (`release/release.toml`, the environment over it), as
/// `rustc-env` values `update::built` reads. Any other build gets them empty.
fn release() {
    println!("cargo:rerun-if-changed=build_release.rs");
    let file = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../../release/release.toml");
    println!("cargo:rerun-if-changed={}", file.display());
    for name in ["RELEASE", "VERSION", "MANIFEST_URL", "PUBLIC_KEY", "TEAM_ID", "NOTES_DIR", "REPORTS_URL", "REPORTS_KEY"] {
        println!("cargo:rerun-if-env-changed=MURDOCK_{name}");
    }
    let env = |name: &str| std::env::var(format!("MURDOCK_{name}")).ok().filter(|v| !v.trim().is_empty());
    let released = env("RELEASE").is_some_and(|v| v == "1");
    let text = std::fs::read_to_string(&file).expect("release/release.toml");
    let table: toml::Table = text.parse().expect("release/release.toml is TOML");
    // The reports key is in no file: a build gets it from its environment or not at all.
    for (name, key) in [
        ("MANIFEST_URL", "manifest_url"),
        ("PUBLIC_KEY", "public_key"),
        ("TEAM_ID", "team_id"),
        ("REPORTS_URL", "reports_url"),
        ("REPORTS_KEY", ""),
    ] {
        let written = table.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let value = if released { env(name).unwrap_or(written) } else { String::new() };
        println!("cargo:rustc-env=BUILT_{name}={}", value.trim());
    }
    println!("cargo:rustc-env=BUILT_RELEASE={}", if released { "1" } else { "" });
    // `MURDOCK_VERSION` lets a rehearsal build two versions of one source (release-rehearse.sh).
    let version = env("VERSION").unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").expect("version"));
    println!("cargo:rustc-env=BUILT_VERSION={}", version.trim());
    release_notes(&env("NOTES_DIR").map_or_else(|| file.with_file_name("notes"), Into::into));
}

/// `release/notes/<version>.md` of every version, which `update::news` reads.
fn release_notes(dir: &std::path::Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("release/notes").map(|f| f.expect("notes").path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "md"));
    files.sort();
    let rows: String = files
        .iter()
        .map(|f| {
            println!("cargo:rerun-if-changed={}", f.display());
            let name = f.file_stem().expect("name").to_string_lossy();
            let path = f.canonicalize().expect("notes file").display().to_string();
            format!("    ({name:?}, include_str!({path:?})),\n")
        })
        .collect();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("release_notes.rs"), format!("const NOTES: &[(&str, &str)] = &[\n{rows}];\n"))
        .expect("write release_notes.rs");
}
