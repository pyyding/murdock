//! The person's own folders are the app's alone, and one file says where they are.
//!
//! A place that opens one behind its own `cfg!(test)` writes into the person's real ledger from an
//! integration test: that is false in everything under `tests/`.

use std::path::{Path, PathBuf};

use murdock_core::brand::{self, Whose};

/// On the line or above it: the name is needed for something that opens no folder of the person's.
const SAID: &str = "// no folder:";

fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        match path.is_dir() {
            true => sources(&path, into),
            false if path.extension().is_some_and(|e| e == "rs") => into.push(path),
            false => {}
        }
    }
}

#[test]
fn only_brand_knows_where_the_persons_folders_are() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for krate in std::fs::read_dir(crates).unwrap().flatten() {
        let src = krate.path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let asks = regex::Regex::new(
        r#"\bdirs::[a-z_]+|\bcfg!\(test\)|\bhome_dir\(\)|"(HOME|XDG_[A-Z]+(_HOME|_DIR))"|\$HOME\b"#,
    )
    .unwrap();
    let brand = crates.join("core/src/brand.rs");
    assert!(asks.is_match(&std::fs::read_to_string(&brand).unwrap()), "the pattern finds nothing any more");
    let mut found = Vec::new();
    for file in files.iter().filter(|f| **f != brand) {
        let text = std::fs::read_to_string(file).unwrap();
        let lines: Vec<_> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            let said = line.contains(SAID) || n > 0 && lines[n - 1].contains(SAID);
            if !said && !line.trim_start().starts_with("//") && asks.is_match(line) {
                found.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "take the folder from `brand` (`home`, `config_dir`, `cache_dir`, `data_dir`, `system_*`, `runtime_dir`), \
         which gives a test none of the person's; or say `{SAID} why`:\n{}",
        found.join("\n")
    );
}

/// This process is what an integration test is: it links the crate, and `cfg(test)` is false in it.
#[test]
fn an_integration_test_gets_none_of_them() {
    assert_eq!(std::env::var_os("HOME"), None, "`just test` starts every test without a home");
    assert_eq!(brand::whose(), Whose::Nobodys);
    for dir in
        [brand::home(), brand::config_dir(), brand::cache_dir(), brand::data_dir(), brand::runtime_dir()]
    {
        assert_eq!(dir, None);
    }
    // What cannot do without one says why, and what to do.
    assert!(brand::no_home().ends_with("set HOME to a folder made for it"), "{}", brand::no_home());
}
