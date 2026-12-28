//! Every language's declarations and mentions, checked against what they were before the
//! grammars became runtime packs. `testdata/lang/<file>` is read as the language its path
//! maps to and printed as `golden/<file>.intel`; `MURDOCK_BLESS=1 cargo test` rewrites the
//! goldens, which is a decision to change behaviour and shows up as a diff in review.

use std::path::{Path, PathBuf};

use super::symbols::{Parsed, qualified};

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/lang")
}

/// The fixture files, by name, skipping the goldens.
pub fn fixture_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .expect("testdata/lang")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Compare `got` with the golden of that name, or write it when blessing.
pub fn golden(name: &str, got: &str) {
    let path = fixtures().join("golden").join(name);
    if std::env::var_os("MURDOCK_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().expect("golden dir")).expect("golden dir");
        std::fs::write(&path, got).expect("write golden");
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if want != got {
        let diff: Vec<String> = want
            .lines()
            .zip(got.lines())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .take(8)
            .map(|(ix, (a, b))| format!("line {}:\n  want {a}\n  got  {b}", ix + 1))
            .collect();
        panic!(
            "{name} differs from its golden ({} vs {} lines). `MURDOCK_BLESS=1 just test` writes it anew: review the diff.\n{}",
            want.lines().count(),
            got.lines().count(),
            diff.join("\n")
        );
    }
}

/// One file's declarations and mentions as sorted lines of text.
pub fn render(parsed: &Parsed) -> String {
    let mut out = Vec::new();
    for (ix, s) in parsed.symbols.iter().enumerate() {
        out.push(format!(
            "symbol {} {} {}-{} @{}",
            qualified(&parsed.symbols, ix),
            s.kind.label(),
            s.start,
            s.end,
            s.line
        ));
    }
    let mut mentions: Vec<String> = parsed
        .mentions
        .iter()
        .flat_map(|(name, at)| {
            at.iter().map(move |o| format!("mention {name} {} {}", o.line, o.shape.label()))
        })
        .collect();
    mentions.sort();
    out.extend(mentions);
    for import in &parsed.imports {
        out.push(format!("import {import}"));
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intel::Lang;
    use crate::intel::symbols::parse;

    #[test]
    fn every_language_reads_its_fixture_as_it_did_before() {
        let mut seen = Vec::new();
        for name in fixture_names() {
            let lang = Lang::of_path(&name).unwrap_or_else(|| panic!("{name} maps to no language"));
            let text = std::fs::read_to_string(fixtures().join(&name)).expect("fixture");
            golden(&format!("{name}.intel"), &render(&parse(lang, &text)));
            seen.push(lang.name().to_string());
        }
        // An Angular template was read as HTML before its pack: every name that read found,
        // on the line it found it, is still found. `(click)` and `*ngIf` were one attribute
        // name each and are the binding's own name now, so they compare without the brackets,
        // and `class.open` is `class` and `open`. What is not found any more is the block
        // syntax the HTML read took for words — `@if`, `track`, `on viewport` — and the `a`
        // inside the string `'a'`: none of them is a name anything declares.
        const SYNTAX: &[&str] = &[
            "if", "else", "for", "of", "track", "empty", "switch", "case", "default", "defer", "on", "let",
            "a",
        ];
        let text = std::fs::read_to_string(fixtures().join("books.component.html")).expect("fixture");
        let lang = Lang::of_path("books.component.html").expect("a language");
        assert_eq!(lang.name(), "angular");
        let now = parse(lang, &text);
        let before =
            std::fs::read_to_string(fixtures().join("golden/books.component.html.as-html.intel")).unwrap();
        let mut lost = Vec::new();
        for line in before.lines().filter(|l| l.starts_with("mention ")) {
            let mut parts = line.split(' ').skip(1);
            let (Some(name), Some(at)) = (parts.next(), parts.next()) else { continue };
            let at: u32 = at.parse().unwrap();
            let found = |n: &str| now.mentions.get(n).is_some_and(|o| o.iter().any(|o| o.line == at));
            let bare = name.trim_matches(|c| "()[]*#".contains(c));
            if !(SYNTAX.contains(&name) || found(name) || found(bare) || bare.split('.').all(found)) {
                lost.push(format!("{name} @{at}"));
            }
        }
        assert!(lost.is_empty(), "the Angular pack lost mentions the HTML read found: {lost:?}");
        for lang in Lang::all().into_iter().filter(|l| crate::intel::pack::is_by_hand(l.name())) {
            assert!(seen.iter().any(|s| s == lang.name()), "no fixture is read as {}", lang.name());
        }
    }
}
