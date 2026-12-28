//! What the tool named, as declarations a card shows. A place that tells the reader nothing is left out: the word
//! they clicked, or the line that imports it, which is where a name leads that the tool cannot follow.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use regex::Regex;

use super::Question;
use super::session::Place;
use super::tool::Server;
use super::version::Version;
use crate::intel::deps::{self, Library, plain};
use crate::intel::lang::Lang;
use crate::intel::peek::{self, Declaration, MAX, Why};
use crate::intel::symbols::{self, Kind, Symbol};

/// Whose file it is, with its path there.
enum Whose {
    Project(String),
    Library(Box<Library>, String),
}

/// What the places are read against.
pub(super) struct Asked<'a> {
    pub question: &'a Question,
    pub version: &'a Version,
    pub server: &'a Server,
    /// The folder the tool is in, which has the language's own declarations.
    pub tool: &'a Path,
    /// The folder the texts of libraries are in that are no files.
    pub read: &'a Path,
    /// The folder it writes in, for a library that comes without its text.
    pub data: Option<&'a Path>,
    /// The text the name was clicked in.
    pub text: &'a str,
}

pub(super) struct Found {
    pub declaration: Declaration,
    /// The word that stands there, where the file declares the name, but nowhere the tool says. It was led there by
    /// an alias, or by something older than the file, such as the map of a build.
    pub instead: Option<String>,
}

pub(super) fn read(asked: &Asked, places: &[Place]) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for place in places {
        let Some(found) = one(asked, place) else { continue };
        let of = |f: &Found| (f.declaration.path.clone(), f.declaration.line, f.declaration.library.clone());
        if !out.iter().any(|o| of(o) == of(&found)) {
            out.push(found);
        }
        if out.len() == MAX {
            break;
        }
    }
    let known: Vec<String> =
        out.iter().filter(|f| f.instead.is_none()).map(|f| f.declaration.path.clone()).collect();
    out.iter_mut().filter(|f| known.contains(&f.declaration.path)).for_each(|f| f.instead = None);
    out
}

fn one(asked: &Asked, place: &Place) -> Option<Found> {
    let Question { path, name, spot, lines, rev, .. } = asked.question;
    let root = asked.question.git.root();
    let lang = Lang::of_path_in(root, path)?;
    let (rel, library, text): (String, Option<Box<Library>>, Arc<str>) =
        match whose(asked, root, lang, &place.file)? {
            Whose::Project(rel) => {
                let text = if rel == *path { asked.text.into() } else { asked.version.text(root, &rel)? };
                (rel, None, text)
            }
            Whose::Library(library, rel) => (rel, Some(library), plain::source(&place.file)?.into()),
        };
    let lang = Lang::of_path_in(root, &rel).filter(|l| l.indexed())?;
    let all: Vec<&str> = text.split('\n').collect();
    let there = byte_in(&text, place.line, place.unit)?;
    let start = text[..there].rfind('\n').map_or(0, |end| end + 1);
    let (number, at) = (text[..start].matches('\n').count() as u32 + 1, there - start);
    let line = all.get(number as usize - 1)?;
    let word = word_at(line, at);
    let theirs = library.is_none() && rel == *path;
    let mut instead = None;
    if theirs && number == spot.line && (at..=at + name.len()).contains(&(spot.column as usize)) {
        return None;
    }
    let (symbol, qualified) = if (place.line, place.unit) == (1, 0) && word != Some(name.as_str()) {
        // The whole file, which is what a module's name means.
        let stem = rel.rsplit('/').next().unwrap_or(&rel).split('.').next().unwrap_or_default().to_string();
        (alone(&stem, Kind::Module, 1), stem)
    } else {
        // `"type"` and `[key: string]` start with none.
        let letters = word.unwrap_or_default();
        let word = word.unwrap_or(name);
        if library.is_none() && is_in_an_import(lang, &text, number) {
            return None;
        }
        let parsed = symbols::parse(lang, &text).symbols;
        let named = |n: &str| parsed.iter().position(|s| s.line == number && s.name == n);
        // `"name": 1` is the name too.
        let written = line[at..].trim_start_matches(['"', '\'', '`', '[']);
        let is_it = word_at(written, 0).is_some_and(|w| bare(w) == bare(name));
        let mut declared = parsed.iter().filter(|s| s.name == *name).peekable();
        if library.is_none() && !is_it && declared.peek().is_some() && !declared.any(|s| s.contains(number)) {
            instead = Some(letters.to_string());
        }
        match named(word).or_else(|| named(name)) {
            Some(ix) => (parsed[ix].clone(), symbols::qualified(&parsed, ix)),
            None => (alone(word, Kind::Variable, number), word.to_string()),
        }
    };
    let mut d = peek::cut(&rel, lang, &all, &symbol, qualified, Why::Exact, *lines)?;
    d.rev = rev.clone().filter(|_| library.is_none() && asked.version.is_apart(&rel));
    d.library = library;
    Some(Found { declaration: d, instead })
}

fn whose(asked: &Asked, root: &Path, lang: Lang, file: &Path) -> Option<Whose> {
    if let Ok(path) = file.strip_prefix(asked.read) {
        let mut parts = path.components();
        let package = parts.next()?.as_os_str().to_str()?;
        let (package, version) = package.split_once('@').map_or((package, None), |(p, v)| (p, Some(v)));
        let library = library(&asked.server.title, file, asked.read, package, version);
        return Some(Whose::Library(Box::new(library), parts.as_path().to_str()?.to_string()));
    }
    if let Ok(rel) = file.strip_prefix(asked.tool) {
        let (title, version) = (&asked.server.title, &asked.server.version);
        let library = library(title, file, asked.tool, title, Some(version));
        return Some(Whose::Library(Box::new(library), rel.to_str()?.to_string()));
    }
    let lang = Lang::of_path(file.to_str()?).unwrap_or(lang);
    if let Some((library, rel)) = deps::library_of(root, &asked.question.path, lang, file) {
        return Some(Whose::Library(Box::new(library), rel));
    }
    // The tool may say where a link leads.
    let real = || PathBuf::from(file.strip_prefix(root.canonicalize().ok()?).ok()?).into();
    let rel: Option<PathBuf> = file.strip_prefix(root).ok().map(Path::to_path_buf).or_else(real);
    if rel.is_none() && asked.server.as_person {
        return elsewhere(&asked.server.title, asked.data, file);
    }
    Some(Whose::Project(rel?.to_str()?.to_string()))
}

/// A file outside the project, where a tool that has the person's own setup finds libraries. Every kind keeps them
/// elsewhere, and nearly all in a folder with their version: `serde-1.0.2`, `lipgloss/v2@v2.1.1`, `go/1.27.5`. One
/// without is told by the language, as its own libraries are.
fn elsewhere(title: &str, data: Option<&Path>, file: &Path) -> Option<Whose> {
    static VERSIONED: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"^(?:(?<name>.+)@(?<of>v?\d.*)|(?<dashed>.+)-(?<after>\d+\.\d+\.\d.*)|(?<bare>v?\d+\.\d+\.\d.*))$").ok()
    });
    let called = |at: &Path| Some(at.file_name()?.to_str()?.to_string());
    let of = |at: &Path| -> Option<(String, String)> {
        let name = called(at)?;
        let found = VERSIONED.as_ref()?.captures(&name)?;
        let part = |name: &str| found.name(name).map(|m| m.as_str().to_string());
        let version = part("of").or_else(|| part("after")).or_else(|| part("bare"))?;
        // A toolchain by its version and system, as rustup keeps them: the folder it is in names nothing.
        if let Some((version, _)) = version.split_once(&format!("-{}-", std::env::consts::ARCH)) {
            return Some((title.to_string(), version.to_string()));
        }
        let above = || called(at.parent()?);
        // `v2` is no name.
        let is_number = |name: &String| name.strip_prefix('v').is_some_and(|n| n.parse::<u32>().is_ok());
        let package =
            part("name").or_else(|| part("dashed")).filter(|name| !is_number(name)).or_else(above)?;
        Some((package, version.trim_start_matches('v').to_string()))
    };
    let is_written = data.is_some_and(|data| file.starts_with(data));
    let known = file.ancestors().skip(1).filter(|_| !is_written).find_map(|at| Some((at, of(at)?)));
    let (home, package, version) = match known {
        Some((at, (package, version))) => (at, package, Some(version)),
        None if is_written => (file.parent()?, title.to_string(), None),
        None => (file.ancestors().take(5).last()?, title.to_string(), None),
    };
    let library = library(title, file, home, &package, version.as_deref());
    Some(Whose::Library(Box::new(library), file.strip_prefix(home).ok()?.to_str()?.to_string()))
}

/// The library at `home` that `file` is of, as the tool called `title` found it.
fn library(title: &str, file: &Path, home: &Path, package: &str, version: Option<&str>) -> Library {
    Library {
        package: package.to_string(),
        version: version.map(str::to_string),
        group: None,
        ecosystem: title.to_string(),
        file: file.to_path_buf(),
        home: home.to_path_buf(),
        import: String::new(),
        docs: None,
        fetched: None,
    }
}

fn is_in_an_import(lang: Lang, text: &str, line: u32) -> bool {
    symbols::import_lines(lang, text).iter().any(|(from, to)| (*from..=*to).contains(&line))
}

fn alone(name: &str, kind: Kind, line: u32) -> Symbol {
    Symbol {
        name: name.to_string(),
        kind,
        start: line,
        end: line,
        line,
        parent: None,
        bases: None,
        body: None,
    }
}

/// The mark of UTF-8, which some files start with and no place counts.
pub(super) const MARK: char = '\u{feff}';

/// Where each line starts as the protocol counts them: a `\r` alone ends one too.
fn starts(text: &str) -> impl Iterator<Item = usize> {
    let first = if text.starts_with(MARK) { MARK.len_utf8() } else { 0 };
    let bytes = text.as_bytes();
    let ends =
        move |at: &usize| bytes[*at] == b'\n' || bytes[*at] == b'\r' && bytes.get(at + 1) != Some(&b'\n');
    std::iter::once(first).chain((first..text.len()).filter(ends).map(|at| at + 1))
}

/// The byte of `text` at a line, from 1, and a UTF-16 unit of it, from 0.
fn byte_in(text: &str, line: u32, unit: u32) -> Option<usize> {
    let start = starts(text).nth(line.checked_sub(1)? as usize)?;
    let mut left = unit as usize;
    for (at, c) in text[start..].char_indices() {
        if left == 0 {
            return Some(start + at);
        }
        if matches!(c, '\n' | '\r') {
            return None;
        }
        left = left.checked_sub(c.len_utf16())?;
    }
    (left == 0).then_some(text.len())
}

/// The line and the UTF-16 unit of it that byte `at` of `text` is.
pub(super) fn place_of(text: &str, at: usize) -> Option<(u32, u32)> {
    let (line, start) = starts(text).take_while(|start| *start <= at).enumerate().last()?;
    Some((line as u32 + 1, text.get(start..at)?.encode_utf16().count() as u32))
}

fn is_no_letter(c: char) -> bool {
    !(c.is_alphanumeric() || matches!(c, '_' | '$' | '#'))
}

fn word_at(line: &str, at: usize) -> Option<&str> {
    let rest = line.get(at..)?;
    let end = rest.find(is_no_letter).unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// A private `#name` is that name.
fn bare(word: &str) -> &str {
    word.trim_start_matches('#')
}

/// Whether the tool, in what it `said` of a name, calls what it means `name`, and not `other` as it does where an
/// alias or a default export leads there. What it calls it comes before its type.
pub(super) fn is_called(said: &str, name: &str, other: &str) -> bool {
    let [name, other] = [bare(name), bare(other)];
    let first = said.split(is_no_letter).map(bare).find(|w| !w.is_empty() && [name, other].contains(w));
    first == Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_and_a_byte_lead_to_each_other() {
        let line = "a ü 日 🦀 end";
        let text = format!("{MARK}{line}\r\n{line}\r{line}\n\n{line}");
        for (at, _) in text.char_indices().chain([(text.len(), ' ')]).filter(|(at, _)| *at >= 3) {
            let (number, unit) = place_of(&text, at).unwrap();
            // Between `\r` and `\n` is no place.
            if !text[..at].ends_with('\r') || !text[at..].starts_with('\n') {
                assert_eq!(byte_in(&text, number, unit), Some(at));
            }
        }
        assert_eq!(place_of(&text, 3), Some((1, 0)));
        assert_eq!(place_of(&text, text.len()), Some((5, 12)));
        assert_eq!(byte_in(line, 1, 7), None, "inside the crab");
        assert_eq!(byte_in(&text, 1, 99), None);
        assert_eq!(byte_in(&text, 6, 0), None);
        assert_eq!(word_at(line, line.len() - 3), Some("end"));
        assert_eq!(word_at(line, 1), None);
    }

    #[test]
    fn a_library_is_called_by_the_folder_with_its_version() {
        let said = |file: &str| match elsewhere("Go", Some(Path::new("/h/cache")), Path::new(file)) {
            Some(Whose::Library(library, rel)) => format!("{} › {rel}", library.label()),
            _ => panic!("{file}"),
        };
        assert_eq!(said("/h/go/pkg/mod/charm.land/lipgloss/v2@v2.1.1/set.go"), "lipgloss 2.1.1 › set.go");
        assert_eq!(
            said("/h/registry/src/index.io-1949cf8c/serde-1.0.2/src/lib.rs"),
            "serde 1.0.2 › src/lib.rs"
        );
        assert_eq!(
            said("/opt/Cellar/go/1.27.5_1/libexec/src/fmt/print.go"),
            "go 1.27.5_1 › libexec/src/fmt/print.go"
        );
        let toolchain = format!("/h/toolchains/1.85.0-{}-unknown-linux-gnu", std::env::consts::ARCH);
        assert_eq!(said(&format!("{toolchain}/lib/core/option.rs")), "Go 1.85.0 › lib/core/option.rs");
        assert_eq!(said("/h/sdk/go/src/fmt/print.go"), "Go › go/src/fmt/print.go");
        assert_eq!(said("/a.go"), "Go › a.go");
        assert_eq!(said("/h/cache/tool-1.2.3/tmp/bba903ef/Guid.cs"), "Go › Guid.cs");
    }

    #[test]
    fn what_a_name_is_called_comes_first() {
        assert!(!is_called("(alias) const two: one", "one", "two"));
        assert!(is_called("(alias) const one: two", "one", "two"));
        assert!(is_called("(property) S.#one: number", "one", ""));
        assert!(!is_called("(index) S[string]: number", "one", ""), "it does not say");
    }
}
