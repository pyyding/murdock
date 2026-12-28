//! Why a name was not found: the one line an empty answer says, in the window, the terminal and the phone.

use std::path::Path;

use tree_sitter::StreamingIterator;

use super::deps::plain;
use super::deps::{self, Unresolved};
use super::exact;
use super::lang::Lang;
use super::peek::Spot;
use super::ready::{self, Reads, State};
use super::shortcuts::{self, Lead, Shortcuts};
use crate::brand::NAME;

/// A name, and where it was read.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub name: &'a str,
    pub from: Option<&'a str>,
    pub on: Option<&'a str>,
    pub spot: Option<&'a Spot>,
}

impl Asked<'_> {
    /// Whether it is a member of something without a name, as in `load().name`: nothing that is called the same is it.
    pub fn is_on_the_unknown(&self) -> bool {
        self.on.is_none() && self.spot.is_some_and(Spot::is_a_member)
    }
}

/// Whether `nothing`, why a name was not found, says already what is said of the tool: that the language is not here.
pub fn says_already(nothing: &str, of_the_tool: &str) -> bool {
    let not_here = exact::not_here("");
    let title = of_the_tool.trim_end_matches('.').strip_suffix(&not_here);
    title.is_some_and(|title| nothing.contains(&deps::without_its_source(title)))
}

/// Why nothing declares it. `miss` is what its libraries said, `files` how many files were asked, none where only the
/// one it was read in was.
pub fn says(root: &Path, asked: &Asked, miss: Option<&Unresolved>, files: usize) -> String {
    let Asked { name, on, .. } = *asked;
    let read = asked.from.map(|from| not_read(root, from).ok_or(from));
    let from = match read {
        Some(Ok(why)) => return why,
        Some(Err(from)) => from,
        None => return nobody(name, files),
    };
    let Some(text) = plain::source(&root.join(from)) else {
        return format!(
            "{from} is not in the clone as it is now, so what it means by `{name}` is not known."
        );
    };
    if asked.is_on_the_unknown() {
        return format!("What stands before `{name}` is not known here, so it cannot be looked up.");
    }
    if let Some(why) = its_own_import(root, from, &text, asked) {
        return why;
    }
    if let Some(lang) = its_language(root, &text, asked) {
        return format!("`{name}` is a word of {} itself.", language(lang));
    }
    if let Some(miss) = miss {
        return miss.says();
    }
    match on {
        Some(on) => format!("It is not known here what `{on}` is, so its `{name}` cannot be looked up."),
        None => nobody(name, files),
    }
}

/// Whether it is a word of its language, for whoever would show where else it is written.
pub(super) fn is_a_word(root: &Path, asked: &Asked) -> bool {
    let read = |from: &str| plain::source(&root.join(from));
    asked.from.and_then(read).is_some_and(|text| its_language(root, &text, asked).is_some())
}

/// The language the name is a word of, in its file's `text`.
fn its_language(root: &Path, text: &str, asked: &Asked) -> Option<Lang> {
    let lang = Lang::of_path_in(root, asked.from?)?;
    (asked.on.is_none() && is_its_own_word(lang, text, asked)).then_some(lang)
}

fn nobody(name: &str, files: usize) -> String {
    match files {
        0 => format!("This file does not declare `{name}`."),
        1 => format!("The one file read here does not declare `{name}`."),
        n => format!("None of the {n} files read here declares `{name}`."),
    }
}

/// How a language is written in a sentence.
pub fn language(lang: Lang) -> String {
    // The same language, in files that hold markup too.
    let name = if lang.name() == "tsx" { "typescript" } else { lang.name() };
    ready::written(name)
}

/// Why no name in the file is followed, where that is so.
pub(super) fn not_read(root: &Path, path: &str) -> Option<String> {
    let entry = match ready::reads_in(root, path) {
        Some(Reads::Here(_)) => {
            let lang = Lang::of_path_in(root, path).filter(|lang| !lang.indexed())?;
            return Some(format!("{NAME} colours {}, and follows no names in it.", language(lang)));
        }
        Some(Reads::Nothing(plain)) => return Some(format!("{NAME} does not read {} yet.", plain.name)),
        Some(Reads::Fetched(entry)) => entry,
        None => {
            let file = path.rsplit('/').next().unwrap_or(path);
            return Some(match file.rsplit_once('.') {
                Some((_, ending)) => format!("{NAME} does not read .{ending} files."),
                None => format!("{NAME} does not read files called {file}."),
            });
        }
    };
    let name = ready::written(&entry.name);
    Some(match ready::state(&entry.name) {
        State::Here => return None,
        State::Fetching => format!("{NAME} is getting {name} right now."),
        State::Missing if ready::fetches() => {
            format!("{NAME} does not have {name} yet, and gets it by itself.")
        }
        State::Missing => format!("{NAME} does not have {name} yet. Add it in Settings, Languages."),
        State::Failed { offline: true, .. } => {
            format!("{NAME} does not have {name} yet, and there is no network. It gets it once there is.")
        }
        State::Failed { why, .. } => {
            format!("{NAME} could not get {name}, and tries again by itself: {}", why.trim_end_matches('.'))
                + "."
        }
        State::Lacks { why } => format!("{why}."),
        State::KeptOut { why } => format!("{name} is kept out: {}.", why.trim_end_matches('.')),
    })
}

/// What is said of a name, or of what it is called on, that the file imports from the project itself.
fn its_own_import(root: &Path, from: &str, text: &str, asked: &Asked) -> Option<String> {
    let name = asked.name;
    let head = asked.on.map(|on| on.split(['.', ':']).next().unwrap_or(on));
    let bound = head.unwrap_or(name);
    let lang = Lang::of_path_in(root, from)?;
    let statements = super::symbols::import_statements(lang, text);
    let (written, called) = statements.iter().find_map(|line| {
        let mut all = super::imports::bindings(from, line)?.into_iter();
        Some((shortcuts::quoted(line)?, all.find(|b| b.local == bound)?.name))
    })?;
    match Shortcuts::new(root).lead(from, written) {
        Lead::File { path, .. } if head.is_some() => {
            if let Some(why) = not_read(root, &path) {
                return Some(format!("`{bound}` comes from {path}. {why}"));
            }
            if Lang::of_path_in(root, &path).is_some_and(|lang| !lang.declares()) {
                return Some(format!(
                    "`{bound}` comes from {path}, a kind of file {NAME} follows no names in."
                ));
            }
            Some(format!("`{bound}` comes from {path}, and no `{name}` is declared there."))
        }
        Lead::File { path, .. } if called == name => {
            Some(format!("`{name}` comes from {path}, which does not declare it itself."))
        }
        Lead::File { path, .. } => {
            Some(format!("`{name}` is only this file's name for what comes from {path}."))
        }
        Lead::Gone(at) => Some(format!("`{written}` stands for {at}, and there is no such file here.")),
        Lead::Unknown => Some(format!(
            "`{written}` is a shortcut of this project, and nothing {NAME} reads says what it stands for."
        )),
        Lead::Library(_) | Lead::Elsewhere => None,
    }
}

/// Whether the language's own colours say the name is part of it: a keyword, `this`, `string`, `len`.
fn is_its_own_word(lang: Lang, text: &str, asked: &Asked) -> bool {
    if let Some(words) = &lang.pack().words {
        return words.is_its_own(asked.name);
    }
    let at = asked.spot.and_then(|spot| spot.byte_in(text));
    let colours = lang.pack().highlight_config(crate::highlight::capture_names());
    let (Some(colours), Some(tree)) = (colours, super::facts::parse(lang, text)) else { return false };
    let names = colours.query.capture_names();
    let own = |ix: u32| {
        let name = names[ix as usize];
        name.contains("builtin") || name.starts_with("keyword")
    };
    let mut cursor = tree_sitter::QueryCursor::new();
    let mut found = cursor.captures(&colours.query, tree.root_node(), text.as_bytes());
    while let Some((m, ix)) = found.next() {
        let capture = m.captures()[*ix];
        let range = capture.node.byte_range();
        if own(capture.index) && at.is_none_or(|at| at == range.start) && text.get(range) == Some(asked.name)
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_that_is_not_here_is_said_once() {
        let nothing = format!("`fmt` {}.", deps::without_its_source("Go"));
        assert_eq!(nothing, "`fmt` comes with Go, whose source is not installed here.");
        assert!(
            says_already(&nothing, &exact::not_here("Go"))
                && says_already(&nothing, "Go is not on this computer.")
        );
        assert!(!says_already(&nothing, "The Go this project asks for is not on this computer."));
        assert!(!says_already(&nothing, &exact::not_here("Rust")));
        assert!(!says_already("The library `x` is not installed here.", &exact::not_here("Go")));
    }
}
