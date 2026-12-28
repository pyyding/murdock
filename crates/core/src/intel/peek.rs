//! The declaration behind a name, with the code it is written as.
//!
//! What `impact` and `uses` answer is "where else is this word written". Peek asks the
//! opposite question — *this* word, where is it declared — and a name match cannot answer it:
//! three declarations named `handleSubmit` is a fine list to scan and a wrong answer to
//! "take me to the definition". There is no compiler here, so this module does not pretend to
//! have picked one. It ranks the candidates on evidence it can name, hands back every one of
//! them with the reason it sits where it does, and lets the reader choose.
//!
//! The evidence is cheap on purpose: where a declaration sits relative to the file asking —
//! in it, imported by it, beside it — and nothing that needs a second pass over the
//! repository. Everything else is "elsewhere", which is honest and often still the answer.

use std::cell::LazyCell;
use std::path::Path;

use serde::Serialize;

use super::deps::plain;
use super::index::Index;
use super::lang::Lang;
use super::meant::Meant;
use super::shortcuts::folder_of;
use super::symbols::{Kind, Symbol};
use crate::git::Git;

/// Lines of a declaration the excerpt carries before the rest becomes a count. Enough for a
/// signature and a short body, which is what a peek is read for; a reader who wants the whole
/// thing opens the file.
pub const LINES: usize = 24;

/// Candidates listed. A name with more declarations than this is a name that needs the
/// References panel, not a popover.
pub const MAX: usize = 8;

/// Lines one **Show above** / **Show below** adds. A screenful is the wrong step — the reader
/// asked for a little more context, not a second page — and a small one means the button is
/// pressed twice, which costs a file read.
pub const STEP: usize = 20;

/// Which end of an excerpt is being opened up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

/// Comment and annotation lines above a declaration that come with it: a doc comment, a
/// `#[derive]`, an `@Override`. What an editor's peek shows, and the half of a declaration
/// that says what it is for.
const PREAMBLE: usize = 6;

/// Lines an excerpt carries even when the declaration is shorter than that. A field, a
/// constant or a type alias is one line, and one line answers nothing: what the reader wants
/// to know about `private final OrderService orders;` is what it sits among. So a short
/// declaration keeps reading into what follows it, and a long one is cut at `lines` as before.
const MIN_LINES: usize = 12;

/// Why a candidate is ranked where it is. Ordered: the first variant is the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The language's own tool says it is this one (`intel::exact`).
    Exact,
    /// Declared in the file the reader is reading.
    SameFile,
    /// The reader's file names this one in an import line — by its module (`OrderService`,
    /// `book-order.service`) or by the package it sits in, which is what a wildcard import
    /// and a sibling class in the same import block both look like.
    Imported,
    /// Declared by a library the reader's file imports it from by name
    /// (`import com.google.gson.GsonBuilder;`), read where the build tool keeps the library's
    /// source (`intel::deps`). An import shadows a same-named class beside the reader, as it
    /// does in Java.
    Library,
    /// Declared beside the reader's file, in the same directory. **This is the Java case**:
    /// two classes in one package use each other with no import line at all, so without this
    /// rung the commonest resolution in the language reads as no evidence.
    SameFolder,
    /// Declared by a library brought in by a wildcard (`import java.util.*;`) or by what
    /// every file imports implicitly (`java.lang`, Rust's prelude). A declaration of the
    /// name in the repository is likelier, so this sorts after the folder and before the rest.
    LibraryWildcard,
    /// Somewhere else in the repository. Not weaker evidence — no evidence.
    Elsewhere,
    /// Declared under the same name written another way: `Order` for `:orders` (`intel::word`).
    OtherSpelling,
    /// The file itself is called that (`intel::word`).
    FileName,
    /// Nothing says where it is declared. The word is written here, and the line looks like where it is made.
    Made,
    /// The word is written here, and no more than that is known.
    Written,
}

/// How an answer was found, the surest first. The card, the terminal and the phone say it in these words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    Exact,
    /// Of a language in a repository, never of an answer.
    Ready,
    ByName,
    ByWord,
}

impl How {
    pub fn label(self) -> &'static str {
        match self {
            How::Exact => "exact",
            How::Ready => "ready",
            How::ByName => "by name",
            How::ByWord => "by word",
        }
    }

    /// What that means, for whoever asks.
    pub fn means(self) -> &'static str {
        match self {
            How::Exact => "what the language’s own tool says a name is",
            How::Ready => "the language’s own tool is there and was not asked yet",
            How::ByName => "what is declared under a name",
            How::ByWord => "the lines a name is written on",
        }
    }
}

impl Why {
    pub fn label(self) -> &'static str {
        match self {
            Why::Exact => "exact",
            Why::SameFile => "same file",
            Why::Imported => "imported here",
            Why::Library => "library, imported here",
            Why::LibraryWildcard => "library, by a wildcard import",
            Why::SameFolder => "same folder",
            Why::Elsewhere => "elsewhere",
            Why::OtherSpelling => "same name, written another way",
            Why::FileName => "a file of this name",
            Why::Made => "looks like where it is made",
            Why::Written => "written here",
        }
    }

    fn how(self) -> How {
        match self {
            Why::Exact => How::Exact,
            Why::FileName | Why::Made | Why::Written => How::ByWord,
            _ => How::ByName,
        }
    }
}

/// One declaration of the name, as a peek shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Declaration {
    pub path: String,
    /// `BookService.reload`, the containers included.
    pub qualified: String,
    pub kind: Kind,
    /// None where the file is in a language nothing here knows.
    pub lang: Option<Lang>,
    /// 1-based line the name itself is written on — where "open the file" lands.
    pub line: u32,
    /// 1-based line the excerpt starts at, which is at or above `line`: a doc comment and the
    /// annotations over the declaration come with it.
    pub start: u32,
    /// The excerpt, one string per line, starting at `start`.
    pub text: Vec<String>,
    /// Lines of the declaration past the end of the excerpt.
    pub more: usize,
    /// Lines the file has, so the card knows whether there is anything left to open up at
    /// either end.
    pub lines: usize,
    pub why: Why,
    /// Where a library's declaration came from; `None` for the repository's own, whose
    /// `path` is relative to the checkout. A library's `path` is inside the library, and
    /// `library.file` is the file on disk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<Box<super::deps::Library>>,
    /// The version of the repository's file the excerpt is of, where the file on disk is another by now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
}

impl Declaration {
    /// How it was found. A file found by what it is called declares nothing.
    pub fn how(&self) -> How {
        if self.kind == Kind::Word { How::ByWord } else { self.why.how() }
    }

    /// The file on disk the excerpt is read from: in the checkout at `root`, or the library's.
    pub fn file_in(&self, root: &Path) -> std::path::PathBuf {
        match &self.library {
            Some(l) => l.file.clone(),
            None => root.join(&self.path),
        }
    }

    /// The whole text the excerpt is of.
    pub fn whole(&self, git: &Git) -> Option<String> {
        match &self.rev {
            Some(rev) => git.show_file(Some(rev), &self.path).ok(),
            None => {
                let at = self.file_in(git.root());
                crate::trace::note_path(&at);
                plain::source(&at)
            }
        }
    }

    /// Its line in the file on disk, which is the one an editor opens.
    pub fn line_on_disk(&self, git: &Git) -> u32 {
        let on_disk = || plain::source(&self.file_in(git.root()));
        let (Some(_), Some(was), Some(now)) = (&self.rev, self.whole(git), on_disk()) else {
            return self.line;
        };
        let (was, now): (Vec<&str>, Vec<&str>) = (was.lines().collect(), now.lines().collect());
        let at = crate::text::Moves::of(&was, &now).now(self.line.saturating_sub(1) as usize);
        at.unwrap_or_else(|gone| gone) as u32 + 1
    }

    /// Where the card says the declaration is: `gson 2.10.1 › com/google/gson/GsonBuilder.java`.
    pub fn place(&self) -> String {
        match &self.library {
            Some(l) => format!("{} › {}:{}", l.label(), self.path, self.line),
            None => format!("{}:{}", self.path, self.line),
        }
    }

    /// The last line of the file the excerpt reaches.
    pub fn end(&self) -> usize {
        self.start as usize + self.text.len().saturating_sub(1)
    }

    /// Lines left to show at that end of the excerpt: what a Show button offers, and zero
    /// where it should not be drawn at all.
    pub fn room(&self, side: Side) -> usize {
        match side {
            Side::Above => self.start.saturating_sub(1) as usize,
            Side::Below => self.lines.saturating_sub(self.end()),
        }
    }
}

/// The same excerpt with `n` more lines at one end, read from the file as it is now.
///
/// Every line comes back off disk rather than being appended to what is held: an excerpt is a
/// window onto a file, and a file that changed under the card should be read as it is instead
/// of having new lines stitched onto stale ones. `None` where the file is gone.
pub fn grow(git: &Git, d: &Declaration, side: Side, n: usize) -> Option<Declaration> {
    grown(&d.whole(git)?, d, side, n)
}

fn grown(text: &str, d: &Declaration, side: Side, n: usize) -> Option<Declaration> {
    let all: Vec<&str> = text.split('\n').collect();
    let total = length(&all);
    let (start, end) = (d.start as usize, d.end());
    let (start, end) = match side {
        Side::Above => (start.saturating_sub(n).max(1), end),
        Side::Below => (start, (end + n).min(total)),
    };
    let body: Vec<String> = all
        .iter()
        .skip(start - 1)
        .take(end + 1 - start)
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    if body.is_empty() {
        return None;
    }
    // Where the declaration ends is what it ended at before, and a Show below that reached it
    // leaves nothing to report.
    let declared_to = d.end() + d.more;
    let end = start + body.len() - 1;
    Some(Declaration {
        start: start as u32,
        text: body,
        more: declared_to.saturating_sub(end),
        lines: total,
        ..d.clone()
    })
}

/// Lines in a file, counting the way a reader does: a file that ends in a newline has not got
/// an empty last line, and offering to show it would be offering nothing.
fn length(all: &[&str]) -> usize {
    match all.last() {
        Some(&"") if all.len() > 1 => all.len() - 1,
        _ => all.len(),
    }
}

/// Every declaration of one name, best candidate first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Peeked {
    pub name: String,
    pub found: Vec<Declaration>,
    /// Declarations past the ones listed.
    pub more: usize,
    /// Files the index holds, so "nothing declares this" can say what was searched.
    pub indexed: usize,
    /// Why a name the file imports from a library has no declaration here, and what would
    /// give it one: the docs, and the command that fetches the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<super::deps::Unresolved>,
    /// Why nothing was found, in one line: there exactly where `found` is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nothing: Option<String>,
    /// How it stands with the language's own tool, where it could say more than this does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<super::exact::Says>,
    /// Where the word is written, for an answer that goes by that (`intel::word`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub places: Option<super::word::Places>,
    /// It is a word of the language itself.
    #[serde(skip)]
    pub is_a_word: bool,
}

impl Peeked {
    /// How the first of it was found.
    pub fn how(&self) -> Option<How> {
        self.found.first().map(Declaration::how)
    }

    /// What an answer that goes by word says of itself: "By word: 6 places in 4 files. …"
    pub fn by_word(&self) -> Option<String> {
        let at = self.places.as_ref()?;
        let how = match self.how()? {
            How::ByWord => "By word",
            _ => "Also written",
        };
        Some(format!("{how}: {}. {}", at.count(), at.why).trim_end().to_string())
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// Nothing was found, or several that nothing tells apart, or no more than where the word is written.
    pub fn is_unsure(&self) -> bool {
        match self.found.as_slice() {
            _ if self.places.is_some() => true,
            [] => true,
            [first, second, ..] => first.why == second.why && first.why != Why::Exact,
            _ => false,
        }
    }

    /// What `near` found, before the repository has been asked. `indexed` is zero because
    /// nothing was indexed; it is only ever read to say what an *empty* answer searched, and a
    /// partial answer with nothing in it is never the answer anybody is shown.
    pub fn partial(name: &str, found: Vec<Declaration>) -> Self {
        Self {
            name: name.to_string(),
            found,
            more: 0,
            indexed: 0,
            library: None,
            nothing: None,
            tool: None,
            places: None,
            is_a_word: false,
        }
    }

    /// The library whose code would say it, where that may be fetched: the file imports the name from there, and nothing
    /// that was found is better known than by its name.
    pub fn wants(&self) -> Option<&super::deps::Want> {
        let want = self.library.as_ref()?.want()?;
        self.found.iter().all(|d| d.why > Why::LibraryWildcard).then_some(want)
    }

    /// The library whose code is fetched after one more press (`Unresolved::offer`), where nothing better is known: the line
    /// that asks for that, and which library it is.
    pub fn offers(&self) -> Option<(String, &super::deps::Want)> {
        let library = self.library.as_ref()?;
        let is_open = match library.is_handed_on {
            true => self.found.first().is_some_and(|d| d.library.is_some()),
            false => self.found.iter().all(|d| d.why > Why::LibraryWildcard),
        };
        library.offer().filter(|_| is_open)
    }

    /// What the lock file says of the library that it offers, where a yes to its name being told is asked.
    pub fn asks_for(&self) -> Option<&super::deps::InLock> {
        self.library.as_ref()?.lock.as_ref().filter(|lock| lock.asks.is_some())
    }

    /// Of a line that only hands the name on, what is said of the library that has it, which nobody may fetch.
    pub fn is_not_followed(&self) -> Option<String> {
        let library = self.library.as_ref().filter(|library| library.is_handed_on)?;
        library.offer().is_none().then(|| super::deps::Unresolved { fetch: None, ..library.clone() }.says())
    }

    /// This with what the file and its libraries say (`near`), now that the code of one more is here. What only goes by
    /// how the name is spelled is no answer beside it.
    pub(super) fn with_code(self, near: Peeked) -> Peeked {
        let mut found: Vec<Declaration> = near.found.into_iter().filter(|d| d.library.is_some()).collect();
        if found.is_empty() {
            let nothing = if self.found.is_empty() { near.nothing.or(self.nothing) } else { self.nothing };
            return Peeked { library: near.library.or(self.library), nothing, ..self };
        }
        found.extend(self.found.into_iter().filter(|d| d.library.is_none() && d.why < Why::OtherSpelling));
        let more = self.more + found.len().saturating_sub(MAX);
        found.truncate(MAX);
        let library = near.library;
        let mut whole = Peeked { found, more, library, nothing: None, places: None, ..self };
        whole.ask_only_if_unsure();
        whole
    }

    /// Another answer may still come, but no tool is offered where there is one clear answer.
    pub(super) fn ask_only_if_unsure(&mut self) {
        let is_unsure = self.is_unsure();
        self.tool.take_if(|says| !is_unsure && !matches!(says, super::exact::Says::Reading { .. }));
    }

    /// Says why the code of that library did not come.
    pub fn did_not_come(&mut self, why: String) {
        let Some(library) = &mut self.library else { return };
        let said = library.says();
        if let Some(lock) = &mut library.lock {
            (lock.failed, lock.want) = (Some(why), None);
        }
        if self.nothing.as_ref() == Some(&said) {
            self.nothing = Some(library.says());
        }
    }

    fn explained(mut self, git: &Git, asked: &super::nothing::Asked) -> Self {
        if self.found.is_empty() {
            self.library = self.library.filter(|_| !asked.is_on_the_unknown());
            let why = super::nothing::says(git.root(), asked, self.library.as_ref(), self.indexed);
            self.is_a_word = super::nothing::is_a_word(git.root(), asked);
            self.nothing = Some(why);
        }
        self
    }
}

/// The near answer, with no index: the clicked file's own declarations, or — where it
/// declares nothing of the name — the library it imports the name from (`intel::deps`). A
/// library name needs no index of the repository, since the import line already says where
/// it comes from.
///
/// One tree-sitter pass over a file that is already on disk: milliseconds, against the seconds a
/// cold index costs — and the answer a reader ⌘-clicking a name they can see declared two screens
/// up was always going to get. `peek` is still what says whether anything else declares the name.
pub fn near(
    git: &Git,
    path: &str,
    name: &str,
    on: Option<&str>,
    spot: Option<&Spot>,
    lines: usize,
) -> Peeked {
    let read = read(git, path);
    let parsed = read.as_ref().map(|(lang, text)| super::symbols::parse(*lang, text)).unwrap_or_default();
    let mut meant = Meant::of(git.root(), Some(path), &parsed.imports, name, on, spot);
    meant.with_bases(|ty| parsed.symbols.iter().filter(|s| s.name == ty).collect());
    meant.with_types_around(git.root(), path, &parsed.symbols, spot);
    let on = meant.on();
    let mut found: Vec<Declaration> = Vec::new();
    let mut settled = false;
    if let Some((lang, text)) = &read {
        let theirs = || vec![path];
        let outside = LazyCell::new(|| meant.is_a_library_s(git.root(), path, &parsed.symbols, spot, theirs));
        let of = Of { path, lang: *lang, symbols: &parsed.symbols, imports: &parsed.imports };
        let mut ranked = candidates(&meant, name, of, || Why::SameFile, || *outside);
        ranked.sort_by_cached_key(|r| {
            (r.import, !fits(on, &r.qualified), order(Some(path), Why::SameFile, path, r.sym, r.less))
        });
        settled = ranked.iter().any(Ranked::declares);
        let all: Vec<&str> = text.split('\n').collect();
        let cut = |r: Ranked| cut(path, *lang, &all, r.sym, r.qualified, r.why, lines);
        found = ranked.into_iter().take(MAX).filter_map(cut).collect();
    }
    if settled {
        return Peeked::partial(name, found);
    }
    let resolved = super::deps::resolve(git.root(), path, name, on, lines).unwrap_or_default();
    let library = resolved.miss;
    let mut all = resolved.found;
    all.append(&mut found);
    let asked = super::nothing::Asked { name, from: Some(path), on, spot };
    Peeked { library, ..Peeked::partial(name, all) }.explained(git, &asked)
}

/// The declarations of `name`, ranked against the file the reader ⌘-clicked in (`from`, a
/// repository-relative path; `None` where the peek came from nowhere in particular).
///
/// `lines` is how much of each declaration to carry — `LINES` for the popover, more for a
/// terminal that has the room.
///
/// `on` is what the name was reached through — `customers` in `stripe.customers.create`
/// (`receiver`). A declaration whose container is that thing ranks above every other of the
/// name, whatever else is known about it: that is the reader saying which `create` they mean.
///
/// `spot` is where it was pressed, which only the reason for an empty answer asks.
pub fn peek(
    git: &Git,
    index: &Index,
    name: &str,
    from: Option<&str>,
    on: Option<&str>,
    spot: Option<&Spot>,
    lines: usize,
) -> Peeked {
    let importer = from.and_then(|p| index.files.get(p));
    let imports = importer.map(|e| e.imports.as_slice()).unwrap_or_default();
    let mut meant = Meant::of(git.root(), from, imports, name, on, spot);
    meant
        .with_bases(|ty| super::impact::declarations(index, ty).into_iter().map(|(_, sym, _)| sym).collect());
    let symbols = importer.map(|e| e.symbols.as_slice()).unwrap_or_default();
    if let Some(from) = from {
        meant.with_types_around(git.root(), from, symbols, spot);
    }
    let on = meant.on();
    // Asked only once something of the project has the name.
    let theirs = || {
        let declare = index.files.iter().filter(|(_, e)| e.symbols.iter().any(|s| s.name == name));
        declare.map(|(path, _)| path.as_str()).collect()
    };
    let outside = LazyCell::new(|| {
        from.is_some_and(|from| meant.is_a_library_s(git.root(), from, symbols, spot, theirs))
    });
    let mut ranked: Vec<Ranked> = Vec::new();
    for (path, entry) in &index.files {
        let of = Of { path, lang: entry.lang, symbols: &entry.symbols, imports: &entry.imports };
        ranked.extend(candidates(&meant, name, of, || why(from, index, importer, path), || *outside));
    }
    let brings = |why: Why, path: &str| {
        why == Why::Imported
            && from
                .zip(importer)
                .is_some_and(|(from, e)| brings(index, &e.imports, from, path, on.unwrap_or(name)))
    };
    let of_its_module = |path: &str| from.is_some_and(|from| meant.is_of_its_module(index, from, path));
    ranked.sort_by_cached_key(|r| {
        let by_import = !brings(r.why, r.path);
        let by_module = !of_its_module(r.path);
        let order = order(from, r.why, r.path, r.sym, r.less);
        (r.import, by_module, !fits(on, &r.qualified), r.why, by_import, order)
    });
    let mut more = ranked.len().saturating_sub(MAX);
    // A declaration in the file or in one it imports is the answer; otherwise the library the
    // file imports the name from is asked, and its declarations take their rank among the rest.
    let settled = ranked.first().is_some_and(|r| {
        r.declares() && (r.why <= Why::Imported || fits(on, &r.qualified) || of_its_module(r.path))
    });
    let mut found: Vec<Declaration> = ranked
        .into_iter()
        .take(MAX)
        .filter_map(|r| excerpt(git, r.path, r.sym, r.qualified, r.why, lines))
        .collect();
    let mut library = None;
    if !settled && let Some(from) = from {
        let resolved = super::deps::resolve(git.root(), from, name, on, lines).unwrap_or_default();
        library = resolved.miss;
        if !resolved.found.is_empty() {
            found.extend(resolved.found);
            // Stable: the library's own order is kept inside its rank.
            found.sort_by_key(|d| d.why);
            more += found.len().saturating_sub(MAX);
            found.truncate(MAX);
        }
    }
    let indexed = index.files.len() + index.waiting;
    let asked = super::nothing::Asked { name, from, on, spot };
    Peeked { more, indexed, library, ..Peeked::partial(name, found) }.explained(git, &asked)
}

/// One candidate, with what it is ranked by.
struct Ranked<'a> {
    why: Why,
    path: &'a str,
    sym: &'a Symbol,
    qualified: String,
    /// Only a file's own name for what it imports (`Meant::is_an_import`).
    import: bool,
    /// `Meant::less_likely`.
    less: bool,
}

/// One file that may declare the name.
struct Of<'a, I> {
    path: &'a str,
    lang: Lang,
    symbols: &'a [Symbol],
    imports: &'a [I],
}

/// What `of` declares of `name` that can be meant.
fn candidates<'a, I: AsRef<str>>(
    meant: &Meant,
    name: &str,
    of: Of<'a, I>,
    why: impl Fn() -> Why,
    outside: impl Fn() -> bool,
) -> Vec<Ranked<'a>> {
    let Of { path, lang, symbols, imports } = of;
    let named = symbols.iter().enumerate().filter(|(_, sym)| sym.name == name);
    let ranked = named.filter_map(|(ix, sym)| {
        let (why, qualified) = (why(), super::symbols::qualified(symbols, ix));
        let can_be = meant.can_be(lang, symbols, ix, &qualified, why)
            && !(outside() && meant.is_only_a_library_s(symbols, ix));
        can_be.then(|| {
            let (import, less) = (meant.is_an_import(path, sym, imports), meant.less_likely(symbols, ix));
            Ranked { why, path, sym, qualified, import, less }
        })
    });
    ranked.collect()
}

impl Ranked<'_> {
    /// Whether it is where the thing is declared. An extension of it (`extension Logger.Level`) is not.
    fn declares(&self) -> bool {
        self.sym.kind != Kind::Impl && !self.import
    }
}

/// Where a candidate sorts. `impl Foo` is not a declaration anybody peeks at — it is the
/// container that makes the methods inside it `Foo.bar` — so it sits below every real one of
/// the same name and is shown only when it is all there is.
///
/// The same key orders `near`'s answer, which is what lets that answer be the first rows of
/// the full one: a candidate picked before the repository replied keeps its place.
/// The **companion** tiebreak inside it is Angular's, and every framework's that splits one
/// thing across two files: `book.component.html` and `book.component.ts` share a stem, so a
/// method ⌘-clicked in a template resolves to its own component and not to the other six in
/// the folder. A template imports nothing, so without this it has only the folder to go on.
///
/// A **typing** — a `.d.ts`, or a file under `node_modules` / a build output — sorts below code
/// written by hand: it is what the compiler reads, and the reader ⌘-clicking `createCharge`
/// wants the body that runs.
fn order(
    from: Option<&str>,
    why: Why,
    path: &str,
    sym: &Symbol,
    less: bool,
) -> (Why, bool, bool, bool, bool, String, u32) {
    let companion = from.map(module_of) == Some(module_of(path));
    (why, !companion, is_typing(path), sym.kind == Kind::Impl, less, path.to_string(), sym.line)
}

pub(super) fn is_typing(path: &str) -> bool {
    path.ends_with(".d.ts")
        || path.ends_with(".d.mts")
        || path.ends_with(".d.cts")
        || path.split('/').any(|p| matches!(p, "node_modules" | "dist" | "build" | "generated"))
}

fn read(git: &Git, path: &str) -> Option<(Lang, String)> {
    let lang = Lang::of_path_in(git.root(), path).filter(|l| l.indexed())?;
    let text = plain::source(&git.root().join(path))?;
    (text.len() <= super::lang::MAX_BYTES).then_some((lang, text))
}

/// Where a name was pressed: its line, 1-based, its 0-based byte column, and what that line says, as the file may
/// say something else by now.
#[derive(Debug, Clone)]
pub struct Spot {
    pub line: u32,
    pub column: u32,
    pub text: String,
}

impl Spot {
    /// Its place in the file's `text`, `None` where that line says something else by now.
    pub fn byte_in(&self, text: &str) -> Option<usize> {
        let mut at = 0;
        let mut lines = text.split('\n');
        for line in lines.by_ref().take(self.line.checked_sub(1)? as usize) {
            at += line.len() + 1;
        }
        (lines.next()?.trim_end_matches('\r') == self.text).then_some(at + self.column as usize)
    }

    /// Whether the name is a member of what stands before it, as in `load().name`.
    pub fn is_a_member(&self) -> bool {
        self.text.get(..self.column as usize).is_some_and(ends_in_access)
    }
}

/// Whether a member is named next. A `->` with a space behind it is an arrow, and a `.` or a `::` with one on either side
/// joins two things (Haskell, PHP, Elixir's types).
pub(super) fn ends_in_access(before: &str) -> bool {
    let close = before.trim_end();
    if close.ends_with("->") {
        return close.len() == before.len();
    }
    // Not where the line begins or ends there: `load()` and `.name` on the next.
    let spaced = |s: &str| {
        let close = s.trim_end_matches([' ', '\t']);
        close.len() < s.len() && !close.is_empty() && !close.ends_with('\n')
    };
    let joins = |by: &str| spaced(before) && close.strip_suffix(by).is_some_and(spaced);
    close.ends_with("?.")
        || (close.ends_with("::") && !joins("::"))
        || (close.ends_with('.') && !close.ends_with("..") && !joins("."))
}

/// The variable or parameter that `name` means at `spot`, declared in the function around it: nobody outside that
/// can name it, so there is nothing else to look for. `None` where it is anything else.
pub fn on_the_spot(git: &Git, path: &str, name: &str, spot: &Spot, lines: usize) -> Option<Declaration> {
    let (lang, text) = read(git, path)?;
    let all: Vec<&str> = text.split('\n').collect();
    let at = spot.byte_in(&text)?;
    if let Some(words) = &lang.pack().words {
        let (line, _) = words.local(&text, name, (spot.line, spot.column)).filter(|_| !spot.is_a_member())?;
        return cut(path, lang, &all, &variable(name, line), name.to_string(), Why::SameFile, lines);
    }
    let tree = super::facts::parse(lang, &text);
    let facts = super::facts::of(lang, &text, tree.as_ref());
    let place = (spot.line, spot.column);
    let its_own = facts.locals.iter().find(|l| l.name == name && (l.line, l.column) == place);
    let in_a_part = || facts.parts.iter().any(|(from, to)| *from <= place && place < *to);
    let is_a_type = || {
        let node = tree.as_ref()?.root_node().descendant_for_byte_range(at, at + name.len())?;
        (node.kind() == "type_identifier").then_some(())
    };
    let is_a_part = || names_a_part(lang, tree.as_ref(), &text, at, name) || in_a_part();
    if its_own.is_none() && (is_a_part() || is_a_type().is_some()) {
        return None;
    }
    let bare = || facts.local(without_dollar(tree.as_ref(), at, name)?, place);
    let local = its_own.or_else(|| facts.local(name, place)).or_else(bare)?;
    let (pressed, name, line) = (name, local.name.as_str(), local.line);
    if super::symbols::parse(lang, &text).symbols.iter().any(|sym| sym.name == pressed && sym.line == line) {
        return None;
    }
    cut(path, lang, &all, &variable(name, line), name.to_string(), Why::SameFile, lines)
}

fn variable(name: &str, line: u32) -> Symbol {
    Symbol {
        name: name.to_string(),
        kind: Kind::Variable,
        start: line,
        end: line,
        line,
        parent: None,
        bases: None,
        body: None,
    }
}

/// `name`, pressed at `at`, without a `$` that the grammar reads as no part of it: `$zone` in Bash.
fn without_dollar<'a>(tree: Option<&tree_sitter::Tree>, at: usize, name: &'a str) -> Option<&'a str> {
    let bare = name.strip_prefix('$')?;
    let (from, to) = (at + 1, at + name.len());
    let node = tree?.root_node().descendant_for_byte_range(from, to)?;
    (node.start_byte() == from && node.end_byte() == to).then_some(bare)
}

/// Whether the name at `at` is one of something else, whatever variable is called the same: what stands behind a
/// `.`, a method, or the label of a field or an argument.
pub(super) fn names_a_part(
    lang: Lang,
    tree: Option<&tree_sitter::Tree>,
    text: &str,
    at: usize,
    name: &str,
) -> bool {
    let Some(before) = text.get(..at) else { return true };
    let accessors = &lang.pack().manifest.conventions.member_access;
    if ends_in_access(before) && accessors.iter().any(|op| before.trim_end().ends_with(op.as_str())) {
        return true;
    }
    let end = at + name.len();
    let Some(node) = tree.and_then(|t| t.root_node().descendant_for_byte_range(at, end)) else {
        return false;
    };
    let kind = node.kind();
    if !kind.contains("shorthand")
        && ["property_identifier", "field_identifier"].iter().any(|k| kind.contains(k))
    {
        return true;
    }
    let Some(parent) = node.parent() else { return false };
    if parent.kind() == "method_invocation" && parent.child_by_field_name("name") == Some(node) {
        return true;
    }
    let after = text.get(end..).unwrap_or_default().trim_start();
    let labels = (after.starts_with(':') && !after.starts_with("::"))
        || (after.starts_with('=') && !after.starts_with("==") && !after.starts_with("=>"));
    labels && ["argument", "name_colon", "literal_element"].iter().any(|k| parent.kind().contains(k))
}

/// What the name at `at` in `text` was reached through: the word before the `.`, `?.`, `::`
/// or `->` in front of it — `customers` in `stripe.customers.create(…)`, `Customer` in
/// `Customer::create`. `None` for a bare name, for a call's result (`build().create`), and
/// for `this` / `self` / `super`, which say "the class I am in" and that is already the
/// same-file rung.
pub fn receiver(text: &str, at: usize) -> Option<&str> {
    let before = text.get(..at)?;
    let before = ["?.", ".", "::", "->"].iter().find_map(|op| before.strip_suffix(op))?;
    let wordish = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let start = before.char_indices().rev().take_while(|(_, c)| wordish(*c)).last()?.0;
    let word = &before[start..];
    (!matches!(word, "this" | "self" | "Self" | "super" | "that")
        && !word.starts_with(|c: char| c.is_ascii_digit()))
    .then_some(word)
}

/// The whole path the name at `at` was reached through: `os.path` in `os.path.join(…)`,
/// `stripe.customers` in `stripe.customers.create(…)`, with a leading `this` / `self` left off.
/// What a library lookup follows from the import that binds its first word (`intel::deps`);
/// ranking uses the last word, as `receiver` gives it.
pub fn receiver_path(text: &str, at: usize) -> Option<String> {
    let (_, mut parts) = reached_through(text, at);
    parts.reverse();
    (!parts.is_empty()).then(|| parts.join("."))
}

/// The words of that path, the last first, and where the first of them starts.
fn reached_through(text: &str, at: usize) -> (usize, Vec<&str>) {
    let (mut start, mut parts) = (at, Vec::new());
    while let Some(word) = receiver(text, start)
        && let Some(before) = text[..start].rfind(word)
    {
        parts.push(word);
        start = before;
    }
    (start, parts)
}

/// Whether the path the name at `at` was reached through is itself a part of something: `queue` in `self.queue.put(x)`
/// and in `made().queue.put(x)`, which is no `queue` the file imports.
pub(super) fn is_reached_on_a_part(text: &str, at: usize) -> bool {
    let (start, parts) = reached_through(text, at);
    !parts.is_empty() && ends_in_access(&text[..start])
}

/// Whether the declaration `qualified` (`Customers.create`) sits in what `on` names. The
/// receiver is a variable, so it is matched loosely against the container's name: case,
/// `_` / `-`, a leading `$` / `_` and a plural `s` are dropped, and the container only has to
/// contain what is left — `customers` fits `Customers`, `CustomerService` and
/// `CustomersResource`, and not `Invoices`.
pub(super) fn fits(on: Option<&str>, qualified: &str) -> bool {
    // A path (`stripe.customers`) is matched on its last word.
    let Some(on) = on.map(|o| o.rsplit(['.', ':']).next().unwrap_or(o)) else { return false };
    let Some((container, _)) = qualified.rsplit_once('.') else { return false };
    let container = container.rsplit('.').next().unwrap_or(container);
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let mut want = squash(on.trim_start_matches(['$', '_']));
    if want.len() > 3 && want.ends_with('s') {
        want.pop();
    }
    want.len() >= 3 && squash(container).contains(&want)
}

/// Whether an import of `from` brings `name`, or the first word of a path, out of the file `path`: two files it imports may
/// both declare it.
fn brings(index: &Index, imports: &[super::index::Shared], from: &str, path: &str, name: &str) -> bool {
    let name = name.split(['.', ':']).next().unwrap_or(name);
    let bound =
        |line: &str| super::imports::binds(from, line).is_some_and(|all| all.iter().any(|b| b == name));
    index.lines_importing(imports, from, path).any(bound)
}

/// What evidence puts a candidate where it is, given the file the question came from and that
/// file's index entry.
fn why(from: Option<&str>, index: &Index, importer: Option<&super::index::Entry>, path: &str) -> Why {
    let Some(from) = from else { return Why::Elsewhere };
    if path == from {
        return Why::SameFile;
    }
    // Named outright: `import …OrderService;`, `from './book-order.service'`. An explicit
    // import beats sitting in the same folder, and in Java it beats it for a reason — an
    // import shadows the same-package class of that name.
    // A qualified import (`import com.stripe.model.Customer;`) names one package's file of that
    // name and no other: the same-named class beside the reader is shadowed, not imported.
    // The path as the import writes it (`./b/response`, `com.acme.orders.OrderService`), so the
    // other folder's file of the same name is not imported by it; or the package a qualified
    // import names, where the package is not the folder.
    let module = module_of(path);
    let named = importer.is_some_and(|e| {
        index.imports_file(&e.imports, from, path)
            || (e.imports_qualified(&module)
                && packages_of(path).iter().any(|p| e.imports_naming(&format!("{p}.{module}"))))
    });
    if named {
        return Why::Imported;
    }
    if folder_of(from) == folder_of(path) {
        return Why::SameFolder;
    }
    // Only the package named, not the class: a wildcard import, or an import of some other
    // class out of the same package. Real evidence, and the weakest of the three. Reached only
    // where the folders differ, so a file's own `package` line can never answer for it.
    match importer.is_some_and(|e| packages_of(path).iter().any(|p| e.imports_naming(p))) {
        true => Why::Imported,
        false => Why::Elsewhere,
    }
}

/// The file as an importer would name it: `book-order.service` for
/// `src/app/book-order.service.ts`, `BookService` never — an import line is matched on the
/// path fragment, which is what every language's import actually writes.
fn module_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name).to_string()
}

/// The directory as a dotted package, longest suffix first —
/// `com.acme.widgets.service`, then `acme.widgets.service`, and so on. A source
/// root (`src/main/java`) is not part of any package name, and rather than teach this module
/// every build layout in existence, every suffix is offered and the importer's own lines
/// decide which one is real.
fn packages_of(path: &str) -> Vec<String> {
    let dir = folder_of(path);
    if dir.is_empty() {
        return Vec::new();
    }
    let parts: Vec<&str> = dir.split('/').collect();
    (0..parts.len())
        .map(|from| parts[from..].join("."))
        // One segment is a directory name, not a package: `service` would match any import
        // line anywhere that happens to contain the word.
        .filter(|p| p.contains('.'))
        .collect()
}

/// Read the declaration out of the working tree. `None` where the file is gone or is not
/// text: the index is keyed by mtime and the disk is allowed to have moved under it.
pub(super) fn excerpt(
    git: &Git,
    path: &str,
    sym: &Symbol,
    qualified: String,
    why: Why,
    lines: usize,
) -> Option<Declaration> {
    let lang = Lang::of_path_in(git.root(), path)?;
    let text = plain::source(&git.root().join(path))?;
    cut(path, lang, &text.split('\n').collect::<Vec<_>>(), sym, qualified, why, lines)
}

/// The excerpt itself, out of a file already in hand.
pub(crate) fn cut(
    path: &str,
    lang: impl Into<Option<Lang>>,
    all: &[&str],
    sym: &Symbol,
    qualified: String,
    why: Why,
    lines: usize,
) -> Option<Declaration> {
    let start = preamble(all, sym.start);
    let last = sym.end.max(sym.start) as usize;
    // The budget is spent on the declaration; the doc comment over it is carried on top, so a
    // short peek shows the signature rather than the comment that introduces it. A declaration
    // shorter than `MIN_LINES` keeps reading past its own end instead of stopping — one line
    // of a field tells the reader nothing they could not already see.
    let above = sym.start as usize - start as usize;
    let span = last - start as usize + 1;
    let taken = span.clamp(MIN_LINES, (above + lines.max(1)).max(MIN_LINES));
    let body: Vec<String> = all
        .iter()
        .skip(start as usize - 1)
        .take(taken)
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    if body.is_empty() {
        return None;
    }
    let shown = start as usize + body.len() - 1;
    Some(Declaration {
        path: path.to_string(),
        qualified,
        kind: sym.kind,
        lang: lang.into(),
        line: sym.line,
        start,
        text: body,
        more: last.saturating_sub(shown),
        lines: length(all),
        why,
        library: None,
        rev: None,
    })
}

/// How far above a declaration its excerpt starts: the run of comment and annotation lines
/// directly over it, at most `PREAMBLE` of them. A blank line ends the run — what is above
/// that belongs to whatever came before.
fn preamble(lines: &[&str], declared: u32) -> u32 {
    let mut at = declared;
    while at > 1 && (declared - at) < PREAMBLE as u32 {
        let Some(above) = lines.get(at as usize - 2) else { break };
        if !is_preamble(above.trim()) {
            break;
        }
        at -= 1;
    }
    at
}

/// A line that belongs to the declaration under it: a comment in any of the bundled
/// languages, a Rust attribute, a Java or TypeScript decorator.
fn is_preamble(line: &str) -> bool {
    ["///", "//!", "//", "/*", "*/", "*", "#[", "#!", "#", "@", "--"].iter().any(|p| line.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_file_and_an_excerpt() -> (tempfile::TempDir, Declaration) {
        let dir = tempfile::tempdir().unwrap();
        let body: String = (1..=60).map(|n| format!("line {n}\n")).collect::<Vec<_>>().concat();
        std::fs::write(dir.path().join("a.rs"), body).unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        let d = Declaration {
            path: "a.rs".into(),
            qualified: "thing".into(),
            kind: Kind::Function,
            lang: Lang::named("rust"),
            line: 21,
            start: 21,
            text: (21..=30).map(|n| format!("line {n}")).collect(),
            more: 4,
            lines: 60,
            why: Why::SameFile,
            library: None,
            rev: None,
        };
        (dir, d)
    }

    #[test]
    fn a_variable_is_found_where_it_is_declared_and_nothing_else_is_taken_for_one() {
        let dir = tempfile::tempdir().unwrap();
        let text = "pub fn total(rows: &[u32]) -> u32 {\n    let mut sum = 0;\n    for row in rows {\n        sum += row;\n    }\n    sum\n}\n\nconst LIMIT: u32 = 3;\nfn small(sum: u32) -> bool {\n    sum < LIMIT\n}\n";
        std::fs::write(dir.path().join("a.rs"), text).unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        let git = Git::open(dir.path()).unwrap();
        let finds = |name: &str, line: u32, nth: usize| {
            let text = text.lines().nth(line as usize - 1).unwrap().to_string();
            let column = text.match_indices(name).nth(nth).unwrap().0 as u32;
            let found = on_the_spot(&git, "a.rs", name, &Spot { line, column, text }, LINES);
            found.map(|d| (d.kind, d.line))
        };
        let var = |line| Some((Kind::Variable, line));
        assert_eq!([finds("sum", 4, 0), finds("sum", 6, 0), finds("sum", 2, 0)], [var(2); 3]);
        assert_eq!(finds("row", 4, 0), var(3));
        assert_eq!(finds("rows", 3, 0), var(1), "a parameter");
        assert_eq!(finds("sum", 11, 0), var(10), "the one of its own function");
        assert_eq!([finds("LIMIT", 11, 0), finds("LIMIT", 9, 0), finds("total", 1, 0)], [None; 3]);
        let moved = Spot { line: 4, column: 8, text: "        sum += 1;".into() };
        assert_eq!(on_the_spot(&git, "a.rs", "sum", &moved, LINES), None, "the file says something else now");
    }

    /// A click takes the `$` with it, which Bash and Perl's lists write apart from the name.
    #[test]
    fn a_variable_is_found_with_the_dollar_it_is_read_by() {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        let git = Git::open(dir.path()).unwrap();
        for (file, text, name, used, declared) in [
            ("a.sh", "all=1\nf() {\n  local one=2\n  g \"$one\" $all\n}\n", "$one", 4, Some(3)),
            ("a.sh", "all=1\nf() {\n  local one=2\n  g \"$one\" $all\n}\n", "$all", 4, Some(1)),
            ("a.pl", "sub f { my @all = (1);\n  g($all[0]); }\n", "$all", 2, Some(1)),
            ("a.js", "function f(el) {\n  g($el);\n}\n", "$el", 2, None),
        ] {
            std::fs::write(dir.path().join(file), text).unwrap();
            let said = text.lines().nth(used - 1).unwrap().to_string();
            let spot = Spot { line: used as u32, column: said.find(name).unwrap() as u32, text: said };
            let found = on_the_spot(&git, file, name, &spot, LINES).map(|d| d.line);
            assert_eq!(found, declared, "{file}: {name}");
        }
    }

    #[test]
    fn a_part_of_something_is_not_the_variable_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        let git = Git::open(dir.path()).unwrap();
        let mut wrong = Vec::new();
        // `«name»` is a part, `‹name›` the variable.
        for (file, text) in [
            (
                "a.py",
                "class A:\n    def __init__(self, name):\n        self.«name» = ‹name›\n        make(«name»=‹name›)\n",
            ),
            (
                "a.ts",
                "function f(name: string) {\n  this.«name» = ‹name>;\n  build().«name»;\n  x\n    .«name»();\n  return [{ «name»: 1 }, { ‹name› }, ...‹name›];\n}\n",
            ),
            (
                "a.rs",
                "fn f(name: u32) -> Foo {\n    let a = x.y().«name»;\n    let b = 0..‹name›;\n    g(Foo { «name»: ‹name› }, Foo { ‹name› })\n}\n",
            ),
            (
                "a.go",
                "package a\n\nfunc f(name int) Foo {\n\tg().«name»()\n\treturn Foo{«name»: ‹name›}\n}\n",
            ),
            ("A.java", "class A {\n  void f(int name) {\n    this.«name» = ‹name›;\n    «name»();\n  }\n}\n"),
            (
                "A.cs",
                "class A {\n  void F(int name) {\n    this.«name» = ‹name›;\n    x?.«name»();\n    G(«name»: ‹name›);\n    var y = new B { «name» = ‹name› };\n  }\n}\n",
            ),
            (
                "a.c",
                "int f(int name) {\n  struct s x = { .«name» = ‹name› };\n  p->«name» = x.«name»;\n  return ‹name›;\n}\n",
            ),
            (
                "a.cpp",
                "int f(int name) {\n  this->«name» = ‹name›;\n  x.«name»();\n  return N::«name» + ‹name›;\n}\n",
            ),
            (
                "a.mm",
                "@implementation A\n- (void)f:(int)name {\n  self.«name» = ‹name›;\n  [x «name»];\n  [x «name»:‹name›];\n}\n@end\n",
            ),
            ("a.zig", "fn f(name: u8) void {\n    x.«name» = ‹name›;\n    g(.{ .«name» = ‹name› });\n}\n"),
            ("a.hs", "f name = g (B { «name» = ‹name› }) ‹name›\n"),
            (
                "a.jl",
                "function f(name)\n    x.«name» = ‹name›\n    g(«name»=‹name›)\n    g(x; «name»=‹name›)\nend\n",
            ),
            (
                "a.groovy",
                "class A {\n  void f(int name) {\n    this.«name» = ‹name›\n    g(«name»: ‹name›)\n    x.«name»()\n  }\n}\n",
            ),
            ("a.rb", "def f(name)\n  x.«name»\n  g(«name»: ‹name›)\n  @a = { «name»: ‹name› }\nend\n"),
            ("a.scala", "class A {\n  def f(name: Int) = {\n    x.«name»\n    g(«name» = ‹name›)\n  }\n}\n"),
            (
                "a.lua",
                "function f(name)\n  x.«name» = ‹name›\n  x:«name»()\n  return { «name» = ‹name› }\nend\n",
            ),
            (
                "a.ex",
                "defmodule A do\n  def f(name) do\n    x.«name»\n    g(«name»: ‹name›)\n    %{«name»: ‹name›}\n  end\nend\n",
            ),
            ("a.r", "f <- function(name) {\n  x$«name» <- ‹name›\n  g(«name» = ‹name›)\n}\n"),
            ("a.bicep", "var a = [for name in all: { «name»: ‹name›, b: x.«name» }]\n"),
            ("a.tf", "locals {\n  a = [for name in b : { «name» = ‹name›, c = x.«name» }]\n}\n"),
            // A type is no variable.
            (
                "a.c",
                "int f(struct «name» *name) {\n  struct «name» *b = ‹name›;\n  return sizeof(struct «name»);\n}\n",
            ),
            (
                "a.cs",
                "class A {\n  void F(int name) {\n    «name» x = ‹name›;\n    var y = new «name»(‹name›);\n    List<«name»> z = G(‹name›);\n  }\n}\n",
            ),
            // Nor is a command, a key or what is called.
            (
                "a.pl",
                "sub f {\n  my $name = 1;\n  my @name = (1);\n  g($h{«name»}, «name» => @‹name›);\n  «name»(‹$name›);\n  $x->«name»;\n  return $a . ‹$name›;\n}\n",
            ),
            (
                "a.sh",
                "f() {\n  local name=1\n  «name» --«name» «name» \"$‹name›\"\n  for x in «name»; do echo ${‹name›}; done\n}\n",
            ),
            ("a.rb", "def f(name)\n  «name»(1)\n  g(:«name», ‹name›)\nend\n"),
            ("a.ex", "defmodule A do\n  def f(name) do\n    «name»(1)\n    g(:«name», ‹name›)\n  end\nend\n"),
            // An arrow and a `.` between spaces reach into nothing.
            (
                "a.ex",
                "defmodule A do\n  def f(name) do\n    fn x -> ‹name› end\n    fn x ->\n      ‹name›\n    end\n  end\nend\n",
            ),
            ("a.hs", "f name = map (\\x -> ‹name›) (g . ‹name›)\n"),
            ("a.jl", "function f(name)\n    map(x -> ‹name›, xs)\nend\n"),
            (
                "a.groovy",
                "class A {\n  void f(int name) {\n    xs.each { x -> ‹name› }\n    println ‹name›\n  }\n}\n",
            ),
            ("a.php", "<?php\nfunction f($name, $x) {\n  $a->«name»();\n  return $x.‹$name›;\n}\n"),
            // A function knows nothing of the script around it.
            ("a.rb", "name = 1\nputs ‹name›\nxs.each { |x| ‹name› }\ndef f\n  «name»\nend\n"),
            ("a.php", "<?php\n$name = 1;\necho ‹$name›;\nfunction f() {\n  return «$name»;\n}\n"),
            ("a.exs", "name = 1\nIO.puts(‹name›)\n"),
        ] {
            let text = text.replace("‹name>", "‹name›");
            let plain = text.replace(['«', '»', '‹', '›'], "");
            std::fs::write(dir.path().join(file), &plain).unwrap();
            for (n, line) in text.lines().enumerate() {
                for (at, mark) in line.match_indices(['«', '‹']) {
                    let column = line[..at].replace(['«', '»', '‹', '›'], "").len() as u32;
                    let said = plain.lines().nth(n).unwrap().to_string();
                    let spot = Spot { line: n as u32 + 1, column, text: said };
                    let name = line[at + mark.len()..].split(['»', '›']).next().unwrap();
                    let found = on_the_spot(&git, file, name, &spot, LINES);
                    if found.is_some() != (mark == "‹") {
                        wrong.push(format!("{file}:{}:{column} {}", n + 1, spot.text));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn an_excerpt_opens_up_at_either_end() {
        let (dir, d) = a_file_and_an_excerpt();
        assert_eq!(d.end(), 30);
        assert_eq!((d.room(Side::Above), d.room(Side::Below)), (20, 30));

        let up = grow(&Git::open(dir.path()).unwrap(), &d, Side::Above, 5).unwrap();
        assert_eq!(up.start, 16);
        assert_eq!(up.text.first().unwrap(), "line 16");
        assert_eq!(up.end(), 30, "growing up does not move the bottom");
        assert_eq!(up.more, 4, "nor what is left of the declaration below");

        let down = grow(&Git::open(dir.path()).unwrap(), &d, Side::Below, 5).unwrap();
        assert_eq!(down.start, 21, "growing down does not move the top");
        assert_eq!(down.end(), 35);
        assert_eq!(down.text.last().unwrap(), "line 35");
        // The declaration ran to line 34; showing past it leaves nothing to report.
        assert_eq!(down.more, 0);
    }

    #[test]
    fn a_file_end_is_where_growing_stops() {
        let (dir, d) = a_file_and_an_excerpt();
        let top = grow(&Git::open(dir.path()).unwrap(), &d, Side::Above, 999).unwrap();
        assert_eq!(top.start, 1);
        assert_eq!(top.room(Side::Above), 0, "and the button goes away");

        let bottom = grow(&Git::open(dir.path()).unwrap(), &d, Side::Below, 999).unwrap();
        assert_eq!(bottom.end(), 60, "the trailing newline is not a line to show");
        assert_eq!(bottom.room(Side::Below), 0);
        assert_eq!(bottom.text.last().unwrap(), "line 60");

        assert!(
            grow(
                &Git::open(dir.path()).unwrap(),
                &Declaration { path: "gone.rs".into(), ..d },
                Side::Below,
                5
            )
            .is_none()
        );
    }

    #[test]
    fn the_preamble_is_the_run_of_comments_directly_over_the_declaration() {
        let file = [
            "use std::io;",   // 1
            "",               // 2
            "/// What it is", // 3
            "/// on two lines",
            "#[inline]",     // 5
            "fn thing() {}", // 6
        ];
        assert_eq!(preamble(&file, 6), 3, "the doc comment and the attribute come with it");
        assert_eq!(preamble(&file, 1), 1, "nothing above the first line");
        assert_eq!(preamble(&file, 3), 3, "a blank line ends the run");
    }

    #[test]
    fn the_preamble_stops_before_it_swallows_the_file() {
        let mut file: Vec<&str> = (0..20).map(|_| "// noise").collect();
        file.push("fn thing() {}");
        let at = preamble(&file, 21);
        assert_eq!(21 - at, PREAMBLE as u32, "at most PREAMBLE lines, however many are there");
    }

    #[test]
    fn a_module_is_the_file_name_without_its_extension() {
        assert_eq!(module_of("src/app/book-order.service.ts"), "book-order.service");
        assert_eq!(module_of("crates/core/src/intel/peek.rs"), "peek");
        assert_eq!(module_of("Makefile"), "Makefile");
    }

    #[test]
    fn a_package_is_read_off_the_directory_longest_suffix_first() {
        let of = packages_of("src/main/java/com/acme/widgets/service/OrderService.java");
        assert_eq!(of.first().map(String::as_str), Some("src.main.java.com.acme.widgets.service"));
        assert!(of.contains(&"com.acme.widgets.service".to_string()), "what the import writes");
        assert!(!of.iter().any(|p| !p.contains('.')), "a lone directory name is not a package");
        assert!(packages_of("README.md").is_empty(), "nothing at the root is in a package");
    }

    #[test]
    fn a_template_resolves_to_its_own_component_before_its_neighbours() {
        let sym = |line: u32| Symbol { kind: Kind::Method, ..variable("reload", line) };
        let from = Some("src/app/book/book.component.html");
        let mut rows = [
            ("src/app/book/author.component.ts", sym(9)),
            ("src/app/book/book.component.ts", sym(40)),
            ("src/app/book/aaa.component.ts", sym(1)),
        ];
        rows.sort_by_key(|(path, sym)| order(from, Why::SameFolder, path, sym, false));
        assert_eq!(rows[0].0, "src/app/book/book.component.ts", "its own component, not the first by name");
    }

    #[test]
    fn a_sibling_in_the_same_directory_is_evidence_even_with_no_import() {
        let here = "src/main/java/com/acme/OrderService.java";
        let there = "src/main/java/com/acme/OrderHandler.java";
        assert_eq!(folder_of(here), folder_of(there));
        assert_eq!(super::why(Some(there), &Index::default(), None, here), Why::SameFolder);
        assert_eq!(
            super::why(Some(there), &Index::default(), None, here.replace("acme", "other").as_str()),
            Why::Elsewhere
        );
        assert_eq!(super::why(Some(here), &Index::default(), None, here), Why::SameFile);
        assert_eq!(
            super::why(None, &Index::default(), None, here),
            Why::Elsewhere,
            "a peek from nowhere has no evidence"
        );
    }

    #[test]
    fn the_receiver_is_the_word_before_the_dot() {
        let line = "const c = await stripe.customers.create({ email });";
        let at = line.find("create").unwrap();
        assert_eq!(receiver(line, at), Some("customers"));
        assert_eq!(receiver(line, line.find("customers").unwrap()), Some("stripe"));
        assert_eq!(receiver(line, line.find("stripe").unwrap()), None, "a bare name");
        assert_eq!(receiver("user?.subscriptions", 6), Some("user"), "optional chaining");
        assert_eq!(receiver("Customer::create()", 10), Some("Customer"));
        assert_eq!(receiver("$this->charges", 7), Some("$this"));
        assert_eq!(receiver("this.reload()", 5), None, "this is the same-file rung");
        assert_eq!(receiver("build().create", 8), None, "a call's result names nothing");
        let line = "return os.path.join(a, b)";
        assert_eq!(receiver_path(line, line.find("join").unwrap()).as_deref(), Some("os.path"));
        let line = "x = this.stripe.customers.create()";
        assert_eq!(receiver_path(line, line.find("create").unwrap()).as_deref(), Some("stripe.customers"));
        assert!(fits(Some("stripe.customers"), "Customers.create"), "ranked on the last word");
    }

    #[test]
    fn a_receiver_fits_its_class_however_the_variable_is_spelt() {
        assert!(fits(Some("customers"), "Customers.create"));
        assert!(fits(Some("customers"), "CustomersResource.create"));
        assert!(fits(Some("customerService"), "CustomerService.create"));
        assert!(fits(Some("_charges"), "stripe.Charges.retrieve"));
        assert!(!fits(Some("customers"), "Invoices.create"));
        assert!(!fits(Some("customers"), "create"), "a free function sits in nothing");
        assert!(!fits(Some("db"), "DbCustomers.create"), "too short to be evidence");
        assert!(!fits(None, "Customers.create"));
    }

    #[test]
    fn the_receiver_outranks_every_other_rung() {
        use super::super::index::Entry;
        let entry = |class: &str, imports: &[&str]| {
            let around = Symbol { kind: Kind::Class, end: 3, ..variable(class, 1) };
            let create = Symbol { kind: Kind::Method, parent: Some(0), ..variable("create", 2) };
            let mut entry = Entry::importing(imports);
            entry.symbols = vec![around, create];
            entry
        };
        let dir = tempfile::tempdir().unwrap();
        let mut index = Index::default();
        for (path, entry) in [
            ("src/a/page.ts", Entry::importing(&["import { Customers } from '../b/customers';"])),
            ("src/a/invoices.ts", entry("Invoices", &[])),
            ("src/b/customers.ts", entry("Customers", &[])),
            ("src/c/subscriptions.ts", entry("Subscriptions", &[])),
        ] {
            let file = dir.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "class A {\n  create() {}\n}\n").unwrap();
            index.files.insert(path.into(), entry);
        }
        let git = Git::of_a_folder(dir.path()).unwrap();
        let first = |on| {
            let peeked = peek(&git, &index, "create", Some("src/a/page.ts"), on, None, LINES);
            peeked.found[0].path.clone()
        };
        assert_eq!(first(Some("subscriptions")), "src/c/subscriptions.ts");
        assert_eq!(first(None), "src/b/customers.ts", "without one, what the file imports");
    }

    #[test]
    fn a_typing_sorts_below_the_code_it_describes() {
        let sym = |line: u32| Symbol { kind: Kind::Function, ..variable("createCharge", line) };
        let mut rows = [
            ("src/billing/charges.d.ts", sym(1)),
            ("dist/billing/charges.js", sym(1)),
            ("src/billing/charges.ts", sym(30)),
        ];
        rows.sort_by_key(|(path, sym)| order(None, Why::Elsewhere, path, sym, false));
        assert_eq!(rows[0].0, "src/billing/charges.ts", "the body that runs, not its typing");
        assert!(is_typing("types/index.d.ts") && !is_typing("src/builder.ts"));
    }

    #[test]
    fn an_explicit_import_beats_a_same_named_class_in_the_same_package() {
        let here = super::super::index::Entry::importing(&["import com.stripe.model.Customer;"]);
        let from = Some("src/main/java/com/acme/billing/Invoice.java");
        let sibling = "src/main/java/com/acme/billing/Customer.java";
        let imported = "src/main/java/com/stripe/model/Customer.java";
        assert_eq!(super::why(from, &Index::default(), Some(&here), imported), Why::Imported);
        assert_eq!(super::why(from, &Index::default(), Some(&here), sibling), Why::SameFolder);
        assert!(Why::Imported < Why::SameFolder, "and the import ranks first");
    }

    #[test]
    fn a_module_with_a_longer_name_is_not_imported_by_a_shorter_one() {
        let here = super::super::index::Entry::importing(&["import { list } from '../lib/payment-intents';"]);
        let from = Some("src/app/checkout.ts");
        assert_eq!(
            super::why(from, &Index::default(), Some(&here), "src/lib/payment-intents.ts"),
            Why::Imported
        );
        assert_eq!(super::why(from, &Index::default(), Some(&here), "src/lib/payment.ts"), Why::Elsewhere);
    }

    #[test]
    fn an_import_names_its_own_folder_s_file_not_another_of_the_same_name() {
        let here = super::super::index::Entry::importing(&["import { Response } from './b/response';"]);
        let from = Some("src/api.ts");
        assert_eq!(super::why(from, &Index::default(), Some(&here), "src/b/response.ts"), Why::Imported);
        assert_eq!(super::why(from, &Index::default(), Some(&here), "src/a/response.ts"), Why::Elsewhere);
    }

    #[test]
    fn a_one_line_declaration_still_comes_back_with_the_code_around_it() {
        let file: Vec<&str> = (1..=40).map(|_| "  private int x;").collect();
        let sym = Symbol { kind: Kind::Field, ..variable("x", 5) };
        let cut = super::cut(
            "A.java",
            Lang::of_path("A.java").unwrap(),
            &file,
            &sym,
            "A.x".into(),
            Why::SameFile,
            LINES,
        )
        .unwrap();
        assert_eq!(cut.text.len(), MIN_LINES, "one line of a field answers nothing");
        assert_eq!(cut.start, 5, "and it starts at the declaration, reading down");
        assert_eq!(cut.more, 0, "nothing of the declaration itself is left over");
    }

    #[test]
    fn evidence_orders_the_candidates_and_an_impl_block_sorts_last() {
        let sym = |kind: Kind, line: u32| Symbol { kind, ..variable("reload", line) };
        let mut rows = [
            (Why::Elsewhere, "z.rs", sym(Kind::Function, 1), String::new()),
            (Why::SameFile, "a.rs", sym(Kind::Impl, 9), String::new()),
            (Why::SameFile, "a.rs", sym(Kind::Method, 4), String::new()),
            (Why::Imported, "b.rs", sym(Kind::Function, 2), String::new()),
        ];
        rows.sort_by_key(|(why, path, sym, _)| order(None, *why, path, sym, false));
        let order: Vec<(Why, Kind)> = rows.iter().map(|(w, _, s, _)| (*w, s.kind)).collect();
        assert_eq!(
            order,
            [
                (Why::SameFile, Kind::Method),
                (Why::SameFile, Kind::Impl),
                (Why::Imported, Kind::Function),
                (Why::Elsewhere, Kind::Function),
            ]
        );
    }
}
