//! Law: a file's kind is read off its name the way the defaults promise
//! (`review::kinds::Rules::kind_of`).
//!
//! Source: `review/kinds.rs` — a Java, Kotlin, Swift or C# test is told by the capital that
//! starts its suffix (`OrderServiceTests.cs` is a test, `Latest.kt` and `Contest.swift` are
//! not); a license, readme or changelog is docs whatever its extension, and a source file
//! named after one is not; `docs/oracle.md` 2026-12-05.
//! Domain: class-style names from a few stems and tails, in three source folders and five
//! languages; files named for docs with and without an extension; code named like them.
//! Reference: `expected` builds the kind from how the name was made.
//! Production path: `murdock_core::review::kinds::Rules::kind_of`, behind the change's kind
//! split, `murdock diff --kind` and the reading order.
//! Prove it rejects: `the_reference_tells_latest_from_a_test`.

mod oracle;

use murdock_core::review::kinds::{Kind, Rules};
use proptest::prelude::*;

const BASES: [&str; 6] = ["Order", "Parser", "Late", "Con", "Attest", "Mani"];
const TAILS: [&str; 8] = ["", "Test", "Tests", "Spec", "Specs", "test", "st", "fest"];
const EXTS: [&str; 5] = ["java", "kt", "swift", "cs", "scala"];
const DIRS: [&str; 3] = ["src", "app/core", "lib/main"];
const DOC_NAMES: [&str; 8] =
    ["LICENSE", "LICENCE", "LICENSE-MIT", "README", "CHANGELOG", "CONTRIBUTING", "AUTHORS", "NOTICE"];
const DOC_EXTS: [&str; 4] = ["", ".txt", ".md", ".rst"];
const LOOKALIKES: [&str; 5] = ["licenses", "license_check", "readmes", "changelog_writer", "noticeboard"];

fn expected_class(base: &str, tail: &str) -> Kind {
    let capital = ["Test", "Tests", "Spec", "Specs"].contains(&tail);
    if capital && base.ends_with(|c: char| c.is_ascii_lowercase()) { Kind::Tests } else { Kind::Code }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_class_named_test_is_a_test_and_a_word_ending_in_test_is_not(
        base in prop::sample::select(&BASES[..]),
        tail in prop::sample::select(&TAILS[..]),
        ext in prop::sample::select(&EXTS[..]),
        dir in prop::sample::select(&DIRS[..]),
    ) {
        let path = format!("{dir}/{base}{tail}.{ext}");
        prop_assert_eq!(Rules::default().kind_of(&path), expected_class(base, tail), "{}", path);
    }

    #[test]
    fn a_license_readme_or_changelog_is_docs_whatever_its_extension(
        name in prop::sample::select(&DOC_NAMES[..]),
        ext in prop::sample::select(&DOC_EXTS[..]),
        dir in prop::sample::select(&["", "pkg/"][..]),
    ) {
        let path = format!("{dir}{name}{ext}");
        prop_assert_eq!(Rules::default().kind_of(&path), Kind::Docs, "{}", path);
    }

    #[test]
    fn code_named_like_a_doc_file_is_code(
        name in prop::sample::select(&LOOKALIKES[..]),
        ext in prop::sample::select(&["rs", "ts", "py", "go"][..]),
        dir in prop::sample::select(&DIRS[..]),
    ) {
        let path = format!("{dir}/{name}.{ext}");
        prop_assert_eq!(Rules::default().kind_of(&path), Kind::Code, "{}", path);
    }
}

#[test]
fn the_reference_tells_latest_from_a_test() {
    assert_eq!(expected_class("Late", "st"), Kind::Code);
    assert_eq!(expected_class("Con", "test"), Kind::Code);
    assert_eq!(expected_class("Order", "Tests"), Kind::Tests);
}
