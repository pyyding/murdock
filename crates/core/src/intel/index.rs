//! Every tracked file of the checkout, parsed: what it declares and what it mentions.
//!
//! The whole repository, not the change — the point of an index is the file the diff does
//! *not* show. git decides what is in it (`ls-files`), so what is ignored, generated or
//! vendored never reaches the parser.
//!
//! It is a cache, and the cache is keyed by size and modification time, the way an editor
//! keys one. That is a statement about bytes on disk, not about a revision: an index built
//! while `main` is checked out does not describe the branch you switch to, and the file it
//! is stored in is the worktree's own `.git` directory so two worktrees never share one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::deps::plain;
use super::lang::{Lang, MAX_BYTES};
use super::symbols::{self, Occurrence, Shape, Symbol};
use crate::git::Git;

/// Bumped when a query, a stored field or the cache's layout changes: every cached entry is then wrong in a way
/// mtime cannot see, and the whole index is parsed again.
const VERSION: u32 = 10;

/// One file as the index holds it: its declarations, the names it writes, and the line and shape
/// of each place it writes them. The names answer "which files could possibly use this" without
/// reading anything; the places answer where, so a file that survives that question is read for
/// its lines and never parsed again.
#[derive(Debug, Clone)]
pub struct Entry {
    pub lang: Lang,
    /// The pack that read it (`Pack::fingerprint`): a pack that changes, or a path another
    /// pack now claims, is a file parsed again even though its bytes are the same.
    pack: String,
    size: u64,
    mtime: i64,
    pub symbols: Vec<Symbol>,
    /// Sorted and deduplicated. Shared with every other file that writes the same name
    /// (`Index::share`): a large repository writes a million names and a sixth as many differ.
    pub names: Vec<Shared>,
    /// Every `import` / `use` line, as written; shared the same way, for the same reason.
    pub imports: Vec<Shared>,
    /// Where each of `names` is written: `places[ends[i - 1]..ends[i]]` is `names[i]`'s, one
    /// list for the file rather than one per name. Kept so a walk reads the lines it wants
    /// rather than parsing every file a common name is in again.
    places: Vec<Occurrence>,
    ends: Vec<u32>,
    /// The parse ran past its budget: the file is known and holds nothing for now.
    pub skipped: bool,
    /// How many builds in a row its parse ran out. A file that ran out once — the machine was
    /// busy — is tried again on the next build; one that keeps running out is held after
    /// `SKIP_RETRIES`, until it changes, rather than costing a full budget every build.
    pub skips: u8,
}

/// A string held once for every file that has it.
pub type Shared = std::sync::Arc<str>;

/// The cache's first bytes, before `VERSION`: a file that does not start so is not read.
const MAGIC: &[u8] = b"murdock-index\0";

/// An entry as the binary cache lays it out: every field always written, the language by name.
#[derive(Serialize, Deserialize)]
struct DiskEntry<'a> {
    #[serde(borrow)]
    lang: std::borrow::Cow<'a, str>,
    pack: String,
    size: u64,
    mtime: i64,
    symbols: Vec<Symbol>,
    // Borrowed from the cache's bytes, and held once as they are read (`entry`).
    #[serde(borrow)]
    names: Vec<&'a str>,
    #[serde(borrow)]
    imports: Vec<&'a str>,
    places: Vec<Occurrence>,
    ends: Vec<u32>,
    skipped: bool,
    skips: u8,
}

/// `DiskEntry` borrowed from an `Entry`, for writing: the same fields in the same order, which
/// postcard lays out the same, so nothing is copied to write the cache.
#[derive(Serialize)]
struct DiskEntryOut<'a> {
    lang: &'a str,
    pack: &'a str,
    size: u64,
    mtime: i64,
    symbols: &'a [Symbol],
    names: &'a [Shared],
    imports: &'a [Shared],
    places: &'a [Occurrence],
    ends: &'a [u32],
    skipped: bool,
    skips: u8,
}

impl<'a> DiskEntryOut<'a> {
    fn of(e: &'a Entry) -> Self {
        DiskEntryOut {
            lang: e.lang.name(),
            pack: &e.pack,
            size: e.size,
            mtime: e.mtime,
            symbols: &e.symbols,
            names: &e.names,
            imports: &e.imports,
            places: &e.places,
            ends: &e.ends,
            skipped: e.skipped,
            skips: e.skips,
        }
    }
}

/// Each string once, however many files have it.
type Held = std::collections::HashSet<Shared>;

fn held(all: &mut Held, s: &str) -> Shared {
    match all.get(s) {
        Some(h) => h.clone(),
        None => {
            let h = Shared::from(s);
            all.insert(h.clone());
            h
        }
    }
}

impl DiskEntry<'_> {
    fn entry(self, all: &mut Held) -> Option<Entry> {
        Some(Entry {
            lang: Lang::named(&self.lang)?,
            pack: self.pack,
            size: self.size,
            mtime: self.mtime,
            symbols: self.symbols,
            names: self.names.into_iter().map(|n| held(all, n)).collect(),
            imports: self.imports.into_iter().map(|n| held(all, n)).collect(),
            places: self.places,
            ends: self.ends,
            skipped: self.skipped,
            skips: self.skips,
        })
    }
}

/// Builds a skipped file is retried on before it is held until it changes.
const SKIP_RETRIES: u8 = 3;

impl Index {
    /// Every declaration that extends or implements a type called `name`.
    pub fn based_on(&self, name: &str) -> &[Declared] {
        let by_base = self.answers.based_on.get_or_init(|| {
            let mut out: HashMap<String, Vec<Declared>> = HashMap::new();
            for (path, entry) in &self.files {
                let path: std::sync::Arc<str> = path.as_str().into();
                for (ix, sym) in entry.symbols.iter().enumerate() {
                    for b in sym.bases.iter().flatten() {
                        out.entry(b.clone()).or_default().push((path.clone(), ix as u32));
                    }
                }
            }
            out
        });
        by_base.get(name).map_or(&[], Vec::as_slice)
    }

    /// How `name` is written where it is declared, for a language in which case tells no names apart. None where that is
    /// as it is said here, or nowhere.
    pub fn as_declared(&self, lang: Lang, name: &str) -> Option<&str> {
        let is_in_it = |(path, _): &Declared| self.files.get(&**path).is_some_and(|entry| entry.lang == lang);
        if !lang.any_case() || self.declared(name).iter().any(is_in_it) {
            return None;
        }
        let same = self.by_name().iter().filter(|(other, _)| other.eq_ignore_ascii_case(name));
        same.filter(|(_, all)| all.iter().any(is_in_it)).map(|(other, _)| other.as_str()).min()
    }

    /// Every declaration called `name`, as (path, index into that file's symbols).
    pub fn declared(&self, name: &str) -> &[Declared] {
        self.by_name().get(name).map_or(&[], Vec::as_slice)
    }

    fn by_name(&self) -> &HashMap<String, Vec<Declared>> {
        self.answers.by_name.get_or_init(|| {
            let mut out: HashMap<String, Vec<Declared>> = HashMap::new();
            for (path, entry) in &self.files {
                let path: std::sync::Arc<str> = path.as_str().into();
                for (ix, sym) in entry.symbols.iter().enumerate() {
                    out.entry(sym.name.clone()).or_default().push((path.clone(), ix as u32));
                }
            }
            out
        })
    }

    /// An index of these files and nothing read from disk: what a test of one question needs.
    #[cfg(test)]
    pub(crate) fn of(files: BTreeMap<String, Entry>) -> Self {
        Index { version: VERSION, files, ..Index::default() }
    }
}

impl Entry {
    /// A file that imports `lines` and declares nothing: what a test of ranking needs.
    #[cfg(test)]
    pub(crate) fn importing(lines: &[&str]) -> Self {
        Entry {
            lang: Lang::named("typescript").expect("bundled"),
            pack: String::new(),
            size: 0,
            mtime: 0,
            symbols: Vec::new(),
            names: Vec::new(),
            imports: lines.iter().map(|l| Shared::from(*l)).collect(),
            places: Vec::new(),
            ends: Vec::new(),
            skipped: false,
            skips: 0,
        }
    }

    /// Whether any import line in this file names `module` — a path fragment such as
    /// `book-order.service`, or a type such as `BookOrderService`. The nearest thing to
    /// resolution available without a compiler, and reported as evidence, never as proof.
    ///
    /// The name has to stand on its own in the line: `book` does not name
    /// `./book-order.service`, nor `Order` name `OrderService`. What may sit either side of it is
    /// punctuation — a quote, a slash, the dot of a package or an extension.
    pub fn imports_naming(&self, module: &str) -> bool {
        !module.is_empty() && self.imports.iter().any(|line| names(line, module))
    }

    /// Whether an import line names `module` as a *Java-style qualified* name — `a.b.Module`,
    /// with a dotted package in front of it. Such a line says which package the module comes
    /// from, so it is evidence for that package's file and against every other of the name.
    pub fn imports_qualified(&self, module: &str) -> bool {
        let dotted = format!(".{module}");
        self.imports.iter().any(|line| {
            line.match_indices(&dotted).any(|(at, _)| {
                let rest = &line[at + dotted.len()..];
                let before = line[..at].chars().next_back();
                before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !rest.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '$'))
                    && !line[..at].contains(['/', '\''])
                    && !line[..at].contains('"')
            })
        })
    }
}

/// A file as the imports of another may name it.
struct Named {
    /// The paths it is imported as, each with whether it is the name to the first dot: that one is a platform's
    /// file (`List.web.tsx`) and only ever imported by a path, never as a bare word.
    bases: Vec<(Vec<String>, bool)>,
    /// What stands between its name and its ending: `web`.
    between: Vec<String>,
    site_dir: Vec<String>,
    /// JavaScript and TypeScript write a module only as a quoted path: a bare word there is a
    /// name the import binds, also in a line too long to keep its quote.
    quoted: bool,
}

impl Named {
    fn new(site: &str, decl: &str) -> Named {
        let (dir, file) = decl.rsplit_once('/').unwrap_or(("", decl));
        // `PostThread/index.tsx` is imported as its folder, `#/screens/PostThread`; so is Rust's
        // `models/mod.rs` (`crate::models`) and Python's `models/__init__.py` (`app.models`).
        let quoted = super::imports::is_script(site);
        let own: &[&str] = if quoted { &["index."] } else { &["index.", "mod.", "__init__."] };
        let folder = own.iter().any(|p| file.starts_with(p));
        let segments =
            |p: &str| -> Vec<String> { p.split('/').filter(|s| !s.is_empty()).map(String::from).collect() };
        // `app.component.ts` is imported as `app.component`, `OrderService.java` as `OrderService`,
        // and React Native's `List.web.tsx` as `List`: the name up to the extension, or to the
        // first dot.
        let bases: Vec<(Vec<String>, bool)> = if folder {
            vec![(segments(dir), false)]
        } else {
            let module = file.rsplit_once('.').map_or(file, |(m, _)| m);
            let stem = file.split_once('.').map_or(file, |(s, _)| s);
            let mut out = vec![(segments(&format!("{dir}/{module}")), false)];
            if stem != module {
                out.push((segments(&format!("{dir}/{stem}")), true));
            }
            out
        };
        let site_dir = segments(site.rsplit_once('/').map_or("", |(d, _)| d));
        let between = file.split('.').skip(1).map(String::from).collect::<Vec<_>>();
        let between = between[..between.len().saturating_sub(1)].to_vec();
        Named { bases, between, site_dir, quoted }
    }

    /// Whether the import `line` writes a path that may be this file's.
    fn by(&self, line: &str) -> bool {
        self.bases.iter().any(|(base, stem)| writes_path(line, &self.site_dir, base, *stem, self.quoted))
    }

    /// Whether `module`, a whole path from the checkout's root, is this file. What stands between its name and its
    /// ending counts as nothing where `form` knows it: `List.web.tsx`, not `List.test.tsx`.
    fn is(&self, module: &str, form: impl Fn(&str) -> bool) -> bool {
        let is = |base: &[String]| base.iter().map(String::as_str).eq(module.split('/'));
        self.bases
            .iter()
            .any(|(base, stem)| is(base) && (!stem || self.between.iter().all(|part| form(part))))
    }
}

/// Whether the import `line` writes the path `base`: its segments, the last the module's name.
fn writes_path(line: &str, site_dir: &[String], base: &[String], pathed: bool, quoted: bool) -> bool {
    let Some(module) = base.last().map(String::as_str) else { return false };
    let token_char = |c: char| c.is_alphanumeric() || "_./:@-$#~".contains(c);
    line.match_indices(module).any(|(at, _)| {
        let end = at + module.len();
        // `payment` is not the start of `payment-intents`: a name joins `-` and `$` as well.
        let joins = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '$');
        if line[end..].starts_with(joins) || line[..at].ends_with(joins) {
            return false;
        }
        let start = line[..at].rfind(|c: char| !token_char(c)).map_or(0, |i| i + 1);
        let token = &line[start..end];
        // The line's first word is its keyword (`import`, `use`, `from`, `using`).
        if line[..start].trim().is_empty() {
            return false;
        }
        let is_path = token.contains(['/', '.', ':']);
        if pathed && !is_path {
            return false;
        }
        // A bare word is a module only where paths are written bare (`import os`, `use
        // models;`) or it is the quoted path itself (`'lodash'`, `"fmt"`): in a line that
        // quotes its path, a bare word is a name it binds (`{ type TextInput }` from
        // `'react-native'`), not the file of that name.
        if !is_path && (quoted || line.contains(['\'', '"', '`'])) {
            let quoted =
                line[..start].ends_with(['\'', '"', '`']) && line[end..].starts_with(['\'', '"', '`']);
            if !quoted {
                return false;
            }
        }
        if token.starts_with("./") || token.starts_with("../") {
            return crate::text::join(&site_dir.join("/"), token).is_some_and(|path| path == base.join("/"));
        }
        // A path written with `/` keeps its dots (`app.component`); a dotted or `::` one is
        // a package path.
        let norm =
            if token.contains('/') { token.to_string() } else { token.replace("::", "/").replace('.', "/") };
        let segs: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
        // The first segment may be a root the file's path does not spell (`crate::`, `@/`,
        // `~/`, `#/`): every segment after it must match.
        let matched = segs.iter().rev().zip(base.iter().rev()).take_while(|(a, b)| **a == b.as_str()).count();
        matched >= 1 && (matched + 1 >= segs.len() || matched >= 2)
    })
}

/// Whether `word` appears in `line` with no identifier character joined to either end.
fn names(line: &str, word: &str) -> bool {
    let joins = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '$');
    line.match_indices(word).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + word.len()..].chars().next();
        !before.is_some_and(joins) && !after.is_some_and(joins)
    })
}

#[cfg(test)]
mod naming {
    use super::Entry;

    #[test]
    fn an_import_names_a_module_only_as_a_whole_word() {
        let ts = Entry::importing(&["import { BookOrderService } from './book-order.service';"]);
        assert!(ts.imports_naming("book-order.service"));
        assert!(!ts.imports_naming("book"), "`book.ts` is not imported by naming `book-order`");
        assert!(!ts.imports_naming("order.service"));
        let java = Entry::importing(&["import com.stripe.model.Customer;"]);
        assert!(java.imports_naming("Customer"));
        assert!(java.imports_naming("com.stripe.model"));
        assert!(!java.imports_naming("Custom"));
        assert!(!java.imports_naming("stripe.mod"));
        assert!(!Entry::importing(&["import x from 'y';"]).imports_naming(""));
    }
}

/// Whether a cached entry still answers for the file on disk.
#[derive(Debug, PartialEq, Eq)]
enum Reuse {
    Yes,
    /// The bytes are the ones parsed, but a different pack (or a changed one) reads them now.
    PackChanged,
    FileChanged,
    /// The same bytes, but the last parse ran out of budget and has retries left.
    Retry,
}

impl Entry {
    fn reuse(&self, file: &Work) -> Reuse {
        let lang = file.lang;
        if self.size != file.size || self.mtime != file.mtime {
            Reuse::FileChanged
        } else if self.skipped && self.skips < SKIP_RETRIES {
            Reuse::Retry
        } else if self.lang != lang || self.pack != lang.pack().fingerprint() {
            Reuse::PackChanged
        } else {
            Reuse::Yes
        }
    }

    pub fn mentions(&self, name: &str) -> bool {
        self.names.binary_search_by(|n| (**n).cmp(name)).is_ok()
    }

    /// Where `name` is written in this file, as the index read it.
    pub fn places_of(&self, name: &str) -> &[Occurrence] {
        let Ok(i) = self.names.binary_search_by(|n| (**n).cmp(name)) else { return &[] };
        let from = if i == 0 { 0 } else { self.ends.get(i - 1).copied().unwrap_or(0) as usize };
        let to = self.ends.get(i).copied().unwrap_or(0) as usize;
        self.places.get(from..to).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Files parsed on this run, because they are new or have changed since the last one.
    pub parsed: usize,
    /// Files taken from the cache untouched.
    pub reused: usize,
    /// Files a grammar reads but that are too big to be worth parsing.
    pub too_big: usize,
    /// Files whose parse ran past its budget, held empty (`Entry::skipped`).
    pub skipped: usize,
    pub ms: u128,
}

/// Where a declaration is: its file, and its place in that file's symbols.
pub type Declared = (std::sync::Arc<str>, u32);

#[derive(Debug, Clone)]
pub struct Index {
    version: u32,
    /// Repository-relative path to what that file holds.
    pub files: BTreeMap<String, Entry>,
    pub stats: Stats,
    /// Files it does not hold yet, none of which writes the name it was read for (`Index::for_name`).
    pub waiting: usize,
    answers: Answers,
    /// What the project's own import paths stand for, as its config files say it now.
    pub shortcuts: std::sync::Arc<super::shortcuts::Shortcuts>,
}

/// What an index works out once and keeps, for as long as its files stay as they are.
#[derive(Debug, Clone, Default)]
struct Answers {
    /// Every declaration by its name, built on the first question: an entrypoints walk asks after a name per call
    /// site, and a scan of every symbol of a 40,000-file repository each time was most of a five-minute walk.
    by_name: std::sync::OnceLock<HashMap<String, Vec<Declared>>>,
    /// Every file by the names it mentions, built the same way: `candidates` asked each of a
    /// large repository's files after each name, and a walk asks after hundreds — half its time.
    mentioned: std::sync::OnceLock<Mentioned>,
    /// The declarations that name each type as a base, built the same way.
    based_on: std::sync::OnceLock<HashMap<String, Vec<Declared>>>,
    /// The folders that hold a Rust crate, as a path writes them (`my_app` for `my-app/src/…`).
    crates: std::sync::OnceLock<BTreeSet<String>>,
    /// The Rust crates by the names their manifests give (`read_crates`).
    named: std::sync::OnceLock<super::scope::Crates>,
    meant: super::scope::Answered,
}

/// The files of the index in order, and for each name the files (by place in that order) that
/// mention it.
#[derive(Debug, Clone, Default)]
struct Mentioned {
    paths: Vec<String>,
    by_name: HashMap<Shared, Vec<u32>>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            version: VERSION,
            files: BTreeMap::new(),
            stats: Stats::default(),
            waiting: 0,
            answers: Answers::default(),
            shortcuts: Default::default(),
        }
    }
}

/// Where a name is written, and what it is written inside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mention {
    pub path: String,
    pub line: u32,
    /// The enclosing declaration, `Api.reload`, when the file has one there.
    pub symbol: Option<String>,
    /// The line itself, trimmed — a use is judged by how it is written, not by its address.
    pub text: String,
    pub shape: Shape,
    /// The file is one the change edits, but this line is not one the diff shows. An
    /// untouched caller in a touched file is still a caller.
    pub in_changed_file: bool,
}

/// The lines each changed file's diff already puts in front of the reader, as inclusive
/// 1-based ranges on the side the file is read from. Mentions inside them are dropped: the
/// question is what the diff does *not* show, and dropping the whole file instead would hide
/// every untouched line of it.
pub type Shown = BTreeMap<String, Vec<(u32, u32)>>;

fn is_shown(shown: &Shown, path: &str, line: u32) -> bool {
    shown.get(path).is_some_and(|ranges| ranges.iter().any(|(a, b)| *a <= line && line <= *b))
}

/// The folder of the Rust crate `path` is in, the empty one for a crate at the repository's root.
fn crate_root(path: &str) -> Option<&str> {
    let path = path.strip_suffix(".rs")?;
    let within = path.rfind("/src/").map(|at| &path[..at]);
    within.or_else(|| path.starts_with("src/").then_some(""))
}

impl Index {
    /// The lines of `imports` that name the file `decl`: the path as the import writes it, compared with the
    /// file's own. A relative path (`./b/response`, `../pricing`) is resolved against `site`'s folder and must
    /// be that file; any other (`com.acme.orders.OrderService`, `crate::models::order`, `@/modules/b/response`,
    /// `app.models`) must end the file's path in every segment after its first (a root such as `crate` or `@`),
    /// or at least in the file and its folder: two files called `response` in two folders are told apart.
    ///
    /// Not a Rust path that starts with the name of another crate than the one both files are in: `base::stack` is
    /// not the `stack.rs` of the crate that writes it. The reverse says nothing: `crate::session` may be
    /// another crate's module, taken in under that name.
    ///
    /// Where the project declares what an import path stands for, that file is named and no other.
    pub fn lines_importing<'a>(
        &self,
        imports: &'a [Shared],
        site: &str,
        decl: &str,
    ) -> impl Iterator<Item = &'a str> {
        let one = crate_root(site).filter(|root| crate_root(decl) == Some(root));
        let named = Named::new(site, decl);
        imports.iter().map(|l| &**l).filter(move |line| match self.declared_lead(&named, site, line) {
            Some(leads_there) => leads_there,
            None => named.by(line) && one.is_none_or(|root| !self.leads_out(line, site, root)),
        })
    }

    /// Whether the import `line` of `site` leads to the file, where the project itself says where it leads.
    fn declared_lead(&self, named: &Named, site: &str, line: &str) -> Option<bool> {
        let written = super::shortcuts::quoted(line).filter(|w| named.quoted && !w.starts_with('.'))?;
        match self.shortcuts.lead(site, written) {
            super::shortcuts::Lead::File { module, .. } => {
                Some(named.is(&module, |part| self.shortcuts.a_form(part)))
            }
            super::shortcuts::Lead::Library(_) | super::shortcuts::Lead::Gone(_) => Some(false),
            super::shortcuts::Lead::Unknown | super::shortcuts::Lead::Elsewhere => None,
        }
    }

    /// Whether one of `site`'s `imports` names the file `decl` (`lines_importing`).
    pub fn imports_file(&self, imports: &[Shared], site: &str, decl: &str) -> bool {
        self.lines_importing(imports, site, decl).next().is_some()
    }

    /// Read the names of the Rust crates of the checkout at `root`: `meant` knows none before.
    pub fn read_crates(&self, root: &Path) {
        self.answers
            .named
            .get_or_init(|| super::scope::Crates::read(root, self.files.keys().map(String::as_str)));
    }

    /// What `written` means in the file `site`, of what is declared at the top of a module and `wanted`.
    pub fn meant(&self, site: &str, written: &str, wanted: super::scope::Wanted) -> super::scope::Meant {
        match self.answers.named.get() {
            Some(crates) => super::scope::meant(self, crates, &self.answers.meant, site, written, wanted),
            None => super::scope::Meant::Unknown,
        }
    }

    /// Whether the Rust import `line` of `site`, in the crate of the folder `root`, starts with another
    /// crate of the repository. A package is mostly called after its folder, with the project's name in
    /// front (`app_base` in `crates/base`). A first word that fits no folder says nothing.
    fn leads_out(&self, line: &str, site: &str, root: &str) -> bool {
        let Some(first) = super::imports::first_word(line) else { return false };
        let named = |path: &str| path.rsplit('/').next().unwrap_or(path).replace('-', "_");
        let crates = self.answers.crates.get_or_init(|| {
            self.files.keys().filter_map(|p| crate_root(p)).map(named).filter(|c| !c.is_empty()).collect()
        });
        let fits =
            |c: &&String| first.strip_suffix(c.as_str()).is_some_and(|f| f.is_empty() || f.ends_with('_'));
        crates.iter().filter(fits).max_by_key(|c| c.len()).is_some_and(|c| *c != named(root))
            && !super::imports::child_module(site, first).any(|p| self.files.contains_key(&p))
    }

    pub fn path_in(git_dir: &Path) -> PathBuf {
        crate::brand::repo_dir(git_dir).join("intel").join("index.bin")
    }

    /// Read the cache, parse what has changed under it, write it back. The first call on a
    /// repository parses everything; the next one parses what you edited.
    pub fn build(git: &Git) -> Result<Index> {
        let building = building(git.root());
        let _one = building.lock().unwrap_or_else(|e| e.into_inner());
        let (index, unread) = Index::known(git, None)?;
        unread.read(index, Priority::Waited)
    }

    /// Enough of the index to answer for `name` asked from the file `from`: what is known already, and every file
    /// that writes the name. No file still unread can change that answer, as an index is asked who writes a name.
    /// What is left is in `Unread`, for the next question.
    ///
    /// `held` is the index of an earlier question, read again where a file is not what it was; without one, the
    /// cache on disk is.
    pub fn for_name(
        git: &Git,
        held: Option<Index>,
        name: &str,
        from: Option<&str>,
        progress: &Progress,
    ) -> Result<(Index, Unread)> {
        let (mut index, mut unread) = Index::known(git, held)?;
        let first = crate::trace::timed("index files that write the name", || {
            writing(&unread.root, &mut unread.work, name, from)
        });
        let parsed = crate::trace::timed("index parse for the name", || {
            parse_all(&unread.root, first, progress, Priority::Waited)
        });
        index.files.extend(parsed);
        index.waiting = unread.work.len();
        Ok((index, unread))
    }

    /// What `held`, or the cache, holds that is still so, and what has to be read.
    fn known(git: &Git, held: Option<Index>) -> Result<(Index, Unread)> {
        let started = Instant::now();
        let cached = Index::path_in(git.git_dir());
        let from_cache = || crate::trace::timed("index cache read", || Index::read(&cached));
        let mut index = held.unwrap_or_else(from_cache);
        let mut stats = Stats::default();

        // What to parse, and what the cache already answers. A file whose size and mtime are
        // unchanged is the file we parsed; anything else is read again.
        let mut work: Vec<Work> = Vec::new();
        let mut repacked = 0usize;
        let mut keep: BTreeMap<String, Entry> = BTreeMap::new();
        for mut file in on_disk(git)? {
            if file.size as usize > MAX_BYTES {
                stats.too_big += 1;
                continue;
            }
            match index.files.remove(&file.path).map(|e| (e.reuse(&file), e)) {
                Some((Reuse::Yes, entry)) => {
                    stats.reused += 1;
                    keep.insert(file.path, entry);
                    continue;
                }
                Some((Reuse::PackChanged, _)) => repacked += 1,
                Some((Reuse::Retry, entry)) => file.skips = entry.skips,
                _ => {}
            }
            work.push(file);
        }
        stats.parsed = work.len();
        if repacked > 0 {
            tracing::info!(target: "murdock::intel", "re-indexing {repacked} files: language packs changed");
        }
        // Nothing to parse, nothing gone and the same version: the file on disk is already this.
        let dirty = !work.is_empty() || !index.files.is_empty() || index.version != VERSION;
        index.files = keep;
        index.version = VERSION;
        if dirty {
            index.answers = Answers::default();
        }
        let root = git.root().to_path_buf();
        index.shortcuts = std::sync::Arc::new(super::shortcuts::Shortcuts::new(&root));
        Ok((index, Unread { root, cached, work, dirty, stats, started }))
    }

    /// Hold each name and each import line once, however many files write it.
    fn share(&mut self) {
        let mut all = Held::new();
        let mut one = |s: &mut Shared| *s = held(&mut all, s);
        for e in self.files.values_mut() {
            e.names.iter_mut().for_each(&mut one);
            e.imports.iter_mut().for_each(&mut one);
        }
    }

    /// A cache that is missing, unreadable or from an older version is simply an empty one.
    fn read(path: &Path) -> Index {
        match std::fs::read(path) {
            Ok(bytes) => Index::from_bin(&bytes).unwrap_or_else(|e| {
                tracing::debug!(target: "murdock::intel", "index cache unreadable: {e:#}");
                Index::default()
            }),
            Err(_) => Index::default(),
        }
    }

    fn write(&self, path: &Path) -> Result<()> {
        crate::disk::write_whole(path, &self.to_bin()?)
    }

    fn to_bin(&self) -> Result<Vec<u8>> {
        let files: Vec<(&str, DiskEntryOut)> =
            self.files.iter().map(|(p, e)| (p.as_str(), DiskEntryOut::of(e))).collect();
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend(postcard::to_stdvec(&files).context("encoding the code index")?);
        Ok(out)
    }

    fn from_bin(bytes: &[u8]) -> Result<Index> {
        let rest = bytes.strip_prefix(MAGIC).context("not a code index")?;
        let (version, body) = rest.split_at_checked(4).context("cut short")?;
        if u32::from_le_bytes(version.try_into()?) != VERSION {
            return Ok(Index::default());
        }
        let files: Vec<(String, DiskEntry<'_>)> =
            postcard::from_bytes(body).context("decoding the code index")?;
        // An entry of a language this run does not read is dropped: those files parse again under
        // whatever claims them now, or drop out.
        let mut all = Held::new();
        let files = files.into_iter().filter_map(|(p, e)| Some((p, e.entry(&mut all)?))).collect();
        Ok(Index { version: VERSION, files, ..Index::default() })
    }

    /// Files that write `name` down anywhere. The cheap half of a lookup: no file is read.
    pub fn candidates(&self, name: &str) -> Vec<&str> {
        let m = self.answers.mentioned.get_or_init(|| {
            let mut out = Mentioned::default();
            for (ix, (path, entry)) in self.files.iter().enumerate() {
                out.paths.push(path.clone());
                for n in &entry.names {
                    out.by_name.entry(n.clone()).or_default().push(ix as u32);
                }
            }
            out
        });
        m.by_name
            .get(name)
            .map_or_else(Vec::new, |ixs| ixs.iter().map(|&i| m.paths[i as usize].as_str()).collect())
    }

    /// How many files write `name`, out of how many are indexed. What rarity is computed from.
    pub fn frequency(&self, name: &str) -> (usize, usize) {
        (self.candidates(name).len(), self.files.len())
    }

    /// Where each of `names` is written, with the declaration around it and the shape of the
    /// syntax around that. Only the candidate files are read, and each is read once however
    /// many names it holds.
    ///
    /// `shown` keeps the diff's own lines out of the answer without keeping the diff's own
    /// *files* out: a caller three hundred lines below the hunk is exactly the thing being
    /// looked for, and it lives in a file the change happens to touch often enough to matter.
    pub fn mentions_of(&self, root: &Path, names: &[String], shown: &Shown) -> MentionsOf {
        let mut wanted: HashMap<&str, Vec<String>> = HashMap::new();
        for name in names {
            for path in self.candidates(name) {
                wanted.entry(path).or_default().push(name.clone());
            }
        }
        self.read_mentions(root, wanted, shown)
    }

    /// Where `name` is written, asked once. `mentions_of` first lists every name of the repository by the files that
    /// write it, which is worth its time and its tens of megabytes only to a walk that asks after hundreds.
    pub fn uses_of(&self, root: &Path, name: &str) -> Vec<Mention> {
        let writes = self.files.iter().filter(|(_, e)| e.mentions(name));
        let wanted = writes.map(|(path, _)| (path.as_str(), vec![name.to_string()])).collect();
        self.read_mentions(root, wanted, &Shown::default()).found.remove(name).unwrap_or_default()
    }

    /// Where `name` is written in the one file at `path`.
    pub fn mentions_in(&self, root: &Path, path: &str, name: &str, shown: &Shown) -> Vec<Mention> {
        let Some(entry) = self.files.get_key_value(path).filter(|(_, e)| e.mentions(name)) else {
            return Vec::new();
        };
        let wanted = HashMap::from([(entry.0.as_str(), vec![name.to_string()])]);
        self.read_mentions(root, wanted, shown).found.remove(name).unwrap_or_default()
    }

    fn read_mentions(&self, root: &Path, wanted: HashMap<&str, Vec<String>>, shown: &Shown) -> MentionsOf {
        let mut out: HashMap<String, Vec<Mention>> = HashMap::new();
        let mut read = 0usize;
        for (path, names) in wanted {
            let Some(entry) = self.files.get(path) else { continue };
            let Some(text) = plain::source(&root.join(path)) else { continue };
            read += 1;
            // Where each name is written is in the index, read when it was built. A file changed
            // since is parsed again, so its lines are the lines on disk.
            let unchanged = std::fs::metadata(root.join(path))
                .is_ok_and(|m| m.len() == entry.size && modified_nanos(&m) == entry.mtime);
            let again = (!unchanged).then(|| symbols::parse(entry.lang, &text));
            let symbols = again.as_ref().map_or(entry.symbols.as_slice(), |p| p.symbols.as_slice());
            let starts: Vec<u32> = std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i as u32 + 1))
                .filter(|&i| (i as usize) < text.len() || i == 0)
                .collect();
            let line_of = |no: u32| -> &str {
                let ix = no as usize - 1;
                let Some(&from) = starts.get(ix) else { return "" };
                let to = starts.get(ix + 1).map_or(text.len(), |&t| t as usize);
                text.get(from as usize..to).unwrap_or("")
            };
            let in_changed_file = shown.contains_key(path);
            for name in names {
                let at = match &again {
                    Some(p) => p.mentions.get(&name).map_or(&[][..], Vec::as_slice),
                    None => entry.places_of(&name),
                };
                for found in at {
                    if is_shown(shown, path, found.line) {
                        continue;
                    }
                    out.entry(name.clone()).or_default().push(Mention {
                        path: path.to_string(),
                        line: found.line,
                        symbol: symbols::at_line(symbols, found.line)
                            .map(|ix| symbols::qualified(symbols, ix)),
                        text: line_of(found.line).trim().to_string(),
                        shape: found.shape,
                        in_changed_file,
                    });
                }
            }
        }
        for found in out.values_mut() {
            found.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        }
        MentionsOf { found: out, files_read: read }
    }
}

/// The answer to `mentions_of`, with the work it cost — a lookup that read four files and one
/// that read four hundred are not the same answer, and the second is the one to be sceptical of.
#[derive(Debug, Clone, Default)]
pub struct MentionsOf {
    pub found: HashMap<String, Vec<Mention>>,
    pub files_read: usize,
}

/// A checkout's index is built by one at a time: whoever comes second finds it in the cache, and two of a large
/// repository side by side would hold it twice.
fn building(root: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    type Each = BTreeMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>;
    static BUILDING: std::sync::Mutex<Each> = std::sync::Mutex::new(BTreeMap::new());
    let mut each = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    each.entry(root.to_path_buf()).or_default().clone()
}

/// The files an index does not hold yet, and what it takes to finish it.
pub struct Unread {
    root: PathBuf,
    cached: PathBuf,
    work: Vec<Work>,
    /// The cache on disk is not what this index holds.
    dirty: bool,
    stats: Stats,
    started: Instant,
}

impl Unread {
    /// The cache on disk is all there is.
    pub fn is_empty(&self) -> bool {
        !self.dirty
    }

    /// The whole index, from one `Index::for_name` gave with this: the rest is read behind everything else the
    /// machine does. `None` where somebody else is at it: theirs will be in the cache.
    pub fn finish(self, index: Index) -> Result<Option<Index>> {
        if !self.dirty {
            return Ok(Some(index));
        }
        let building = building(&self.root);
        let _one = match building.try_lock() {
            Ok(one) => one,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
        };
        self.read(index, Priority::Behind).map(Some)
    }

    fn read(mut self, mut index: Index, priority: Priority) -> Result<Index> {
        let parsed = crate::trace::timed("index parse", || {
            parse_all(&self.root, self.work, &Progress::default(), priority)
        });
        index.files.extend(parsed);
        index.waiting = 0;
        index.answers = Answers::default();
        // What the cache held was shared as it was read; only what was parsed now is new.
        if self.stats.parsed > 0 {
            crate::trace::timed("index share", || index.share());
        }
        self.stats.skipped = index.files.values().filter(|e| e.skipped).count();
        self.stats.ms = self.started.elapsed().as_millis();
        index.stats = self.stats;
        tracing::info!(
            target: "murdock::intel",
            "index {} files ({} parsed, {} reused) in {}ms",
            index.files.len(), self.stats.parsed, self.stats.reused, self.stats.ms
        );
        if self.dirty {
            crate::trace::timed("index cache write", || index.write(&self.cached))?;
        }
        Ok(index)
    }
}

/// How far a reading somebody waits for has come, for whoever draws the wait.
#[derive(Debug, Default)]
pub struct Progress {
    read: std::sync::atomic::AtomicUsize,
    of: std::sync::atomic::AtomicUsize,
}

impl Progress {
    /// The files read, and how many there are to read.
    pub fn now(&self) -> (usize, usize) {
        let get = |n: &std::sync::atomic::AtomicUsize| n.load(std::sync::atomic::Ordering::Relaxed);
        (get(&self.read), get(&self.of))
    }
}

/// One file of the checkout that a grammar reads, as it is on disk now.
struct Work {
    path: String,
    lang: Lang,
    size: u64,
    mtime: i64,
    /// How many builds in a row its parse ran out (`Entry::skips`).
    skips: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Priority {
    /// A person waits for it.
    Waited,
    Behind,
}

/// `f` for each of `all`, on half the machine's cores, each thread taking the next as it is done with one. The
/// other half is quicker by a fifth at most, and every thread that parses holds megabytes of grammars. The answers
/// come in no order.
fn on_many_cores<T: Sync, R: Send>(
    all: &[T],
    priority: Priority,
    f: impl Fn(usize, &T) -> Option<R> + Sync,
) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = (cores / 2).max(1).min(all.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let work = || {
            if priority == Priority::Behind {
                crate::work::give_way();
            }
            let taken = || next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            super::pack::one_parser(|| {
                std::iter::repeat_with(taken)
                    .map_while(|ix| Some((ix, all.get(ix)?)))
                    .filter_map(|(ix, one)| f(ix, one))
                    .collect::<Vec<R>>()
            })
        };
        let threads: Vec<_> = (0..threads).map(|_| crate::work::spawn_scoped(scope, "index", work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    })
}

/// What a tracked file is. None for a link that leads out of the checkout, where it may be to what never ends, and
/// for what is neither a file nor a folder. One called like a file is held as empty.
fn of_the_checkout(root: &Path, path: &str) -> Option<std::fs::Metadata> {
    let at = root.join(path);
    let mut meta = at.symlink_metadata().ok()?;
    if meta.is_symlink() {
        at.canonicalize().ok()?.starts_with(root.canonicalize().ok()?).then_some(())?;
        meta = at.metadata().ok()?;
    }
    (meta.is_file() || meta.is_dir()).then_some(meta)
}

/// The checkout's files that a grammar reads, with their size and time.
fn on_disk(git: &Git) -> Result<Vec<Work>> {
    let mut tracked = crate::trace::timed("index ls-files", || git.tracked_files())?;
    // A path in conflict is listed once for each side of it.
    tracked.dedup();
    crate::trace::timed("index stat", || {
        Ok(on_many_cores(&tracked, Priority::Waited, |_, path| {
            let lang = Lang::of_path_in(git.root(), path).filter(|l| l.indexed())?;
            let meta = of_the_checkout(git.root(), path)?;
            Some(Work { path: path.clone(), lang, size: meta.len(), mtime: modified_nanos(&meta), skips: 0 })
        }))
    })
}

/// Takes out of `work` the files that write `name`, and `from`. They are read here for the text alone: git's own
/// search answers from its index where a file is marked as unchanged, and would miss an edit there.
fn writing(root: &Path, work: &mut Vec<Work>, name: &str, from: Option<&str>) -> Vec<Work> {
    let any_case = from.and_then(|from| Lang::of_path_in(root, from)).filter(|lang| lang.any_case());
    let lower = name.to_ascii_lowercase();
    let hits: std::collections::HashSet<usize> = on_many_cores(work, Priority::Waited, |ix, file| {
        let writes = || {
            plain::source(&root.join(&file.path)).is_some_and(|text| match any_case {
                Some(lang) if lang == file.lang => text.to_ascii_lowercase().contains(&lower),
                _ => text.contains(name),
            })
        };
        (from == Some(file.path.as_str()) || writes()).then_some(ix)
    })
    .into_iter()
    .collect();
    let mut ix = 0..;
    let (first, rest) =
        std::mem::take(work).into_iter().partition(|_| ix.next().is_some_and(|i| hits.contains(&i)));
    *work = rest;
    first
}

/// Parse a batch on many cores. tree-sitter holds no shared state, so this is a
/// plain split of the list; the only reason it is not one thread per file is spawn cost.
fn parse_all(
    root: &Path,
    mut work: Vec<Work>,
    progress: &Progress,
    priority: Priority,
) -> Vec<(String, Entry)> {
    // Biggest first: a folder's few large files taken last would leave one thread to end alone.
    work.sort_by_key(|w| std::cmp::Reverse(w.size));
    progress.of.store(work.len(), std::sync::atomic::Ordering::Relaxed);
    on_many_cores(&work, priority, |_, file| {
        let entry = entry_of(root, file);
        progress.read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some((file.path.clone(), entry?))
    })
}

/// One file parsed into what the index holds of it. A parse past its budget is kept as a
/// skipped, empty entry, counted: tried again on the next builds, held after `SKIP_RETRIES`.
/// One that ran out by its own work is known by then, and those tries end at once (`slow`).
fn entry_of(root: &Path, file: &Work) -> Option<Entry> {
    let &Work { ref path, lang, size, mtime, skips } = file;
    let at = root.join(path);
    // What is not text a grammar reads is held as empty, or it would be new to every index that is asked for.
    let text = match plain::bytes(&at, true, MAX_BYTES as u64) {
        Some(bytes) => String::from_utf8(bytes).unwrap_or_default(),
        None if at.is_dir() => String::new(),
        None => return None,
    };
    let parsed = symbols::parse(lang, &text);
    let mut mentions: Vec<(String, Vec<Occurrence>)> = parsed.mentions.into_iter().collect();
    mentions.sort_by(|a, b| a.0.cmp(&b.0));
    let mut places = Vec::new();
    let mut ends = Vec::with_capacity(mentions.len());
    let mut names = Vec::with_capacity(mentions.len());
    for (name, at) in mentions {
        places.extend(at);
        ends.push(places.len() as u32);
        names.push(Shared::from(name));
    }
    Some(Entry {
        lang,
        pack: lang.pack().fingerprint(),
        size,
        mtime,
        symbols: parsed.symbols,
        names,
        imports: parsed.imports.into_iter().map(Shared::from).collect(),
        places,
        ends,
        skipped: parsed.abandoned,
        skips: if parsed.abandoned { skips.saturating_add(1) } else { 0 },
    })
}

fn modified_nanos(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(lang: Lang, size: u64, mtime: i64, skips: u8) -> Work {
        Work { path: "a.rs".into(), lang, size, mtime, skips }
    }

    fn entry(lang: Lang, pack: String) -> Entry {
        Entry { lang, pack, size: 10, mtime: 7, ..Entry::importing(&[]) }
    }

    proptest::proptest! {
        /// Law: of files with one name in several crates, a `use` that starts with a crate's name is of the
        /// one in that crate and of none in the crate that writes it, alone or in a group, whatever the
        /// project puts in front of its packages' names; `crate::` is of its own; and a first word that fits
        /// no folder is taken for either.
        #[test]
        fn a_rust_path_is_of_the_crate_it_starts_with(
            all in proptest::sample::subsequence(vec!["base", "app", "app-base", "shop"], 2..=4),
            at in proptest::collection::vec(0..4usize, 2),
            front in proptest::sample::select(vec!["", "acme_", "my_co_"]),
            how in proptest::sample::select(vec!["{}::stack", "{}::{session, stack}", "::{}::{stack::{self, run}}"]),
            public in proptest::sample::select(vec!["", "pub ", "pub(crate) "]),
        ) {
            let (own, other) = (all[at[0] % all.len()], all[at[1] % all.len()]);
            let file = |c: &str| format!("crates/{c}/src/cli/stack.rs");
            let site = format!("crates/{own}/src/window.rs");
            let paths = all.iter().map(|c| file(c)).chain([site.clone()]);
            let index = Index::of(paths.map(|p| (p, Entry::importing(&[]))).collect());
            let named = |first: &str| {
                let line = format!("{public}use {};", how.replacen("{}", first, 1));
                index.imports_file(&[line.as_str().into()], &site, &file(own))
            };
            let package = format!("{front}{}", other.replace('-', "_"));
            proptest::prop_assert_eq!(named(&package), own == other, "{} written in {}", package, own);
            proptest::prop_assert!(named("crate") && named("unlike"));
        }
    }

    /// An entry in a language no loaded pack reads (an installed `nobody` pack, removed) drops out
    /// alone; the rest of the cache is kept rather than the repository parsed again.
    #[test]
    fn an_entry_in_a_language_no_pack_reads_drops_out_alone() {
        let html = Lang::named("html").unwrap();
        let mut index = Index::default();
        index.files.insert("a.html".into(), entry(html, html.pack().fingerprint()));
        index.files.insert("b.nobody".into(), entry(html, String::new()));
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("index.bin");
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&VERSION.to_le_bytes());
        let files: Vec<(&str, DiskEntryOut)> = index
            .files
            .iter()
            .map(|(p, e)| {
                (
                    p.as_str(),
                    DiskEntryOut {
                        lang: if p == "b.nobody" { "nobody" } else { "html" },
                        ..DiskEntryOut::of(e)
                    },
                )
            })
            .collect();
        out.extend(postcard::to_stdvec(&files).unwrap());
        std::fs::write(&bin, out).unwrap();
        assert_eq!(Index::read(&bin).files.keys().collect::<Vec<_>>(), vec!["a.html"]);
    }

    /// The app and the command line may both read one repository for the first time.
    #[test]
    fn two_that_write_the_cache_at_once_both_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");
        std::thread::scope(|s| {
            for _ in 0..4 {
                crate::work::spawn_scoped(s, "index", || {
                    (0..200).for_each(|_| Index::default().write(&path).unwrap());
                });
            }
        });
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(left, ["index.bin"]);
    }

    /// The cache reads back exactly what was written.
    #[test]
    fn the_cache_round_trips() {
        let html = Lang::named("html").unwrap();
        let mut index = Index::default();
        let mut e = entry(html, html.pack().fingerprint());
        e.names = vec!["alpha".into(), "beta".into()];
        e.imports = vec!["import x".into()];
        e.skips = 2;
        index.files.insert("a.html".into(), e);
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("index.bin");
        index.write(&bin).unwrap();
        let read = Index::read(&bin);
        let (a, b) = (&index.files["a.html"], &read.files["a.html"]);
        assert_eq!((a.lang, &a.pack, a.size, a.mtime), (b.lang, &b.pack, b.size, b.mtime));
        assert_eq!((&a.names, &a.imports, a.skips, a.skipped), (&b.names, &b.imports, b.skips, b.skipped));
        assert_eq!(a.symbols.len(), b.symbols.len());
        std::fs::write(&bin, b"not an index").unwrap();
        assert!(Index::read(&bin).files.is_empty(), "a broken cache is an empty one");
    }

    /// A file whose parse runs out of budget is held as skipped and empty, not as a failure.
    #[test]
    fn a_parse_past_its_budget_is_a_skipped_entry() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path();
        std::fs::write(tmp.join("a.rs"), "fn f() { let x = 1; }\n".repeat(2_000)).unwrap();
        let rust = Lang::named("rust").unwrap();
        let entry = crate::intel::pack::with_budget(std::time::Duration::ZERO, || {
            entry_of(tmp, &work(rust, 1, 1, 0)).unwrap()
        });
        assert!(entry.skipped && entry.symbols.is_empty() && entry.names.is_empty());
        assert_eq!(entry.skips, 1);
        let ok = entry_of(tmp, &work(rust, 1, 1, entry.skips)).unwrap();
        assert!(!ok.skipped && ok.skips == 0, "a parse that fits clears the count");
    }

    /// A file that ran out of budget once — the machine was busy — is tried again on the next
    /// builds, and held until it changes only once it has run out `SKIP_RETRIES` times in a row.
    #[test]
    fn a_skipped_file_is_retried_before_it_is_held() {
        let rust = Lang::named("rust").unwrap();
        let mut e = entry(rust, rust.pack().fingerprint());
        e.skipped = true;
        for skips in 1..SKIP_RETRIES {
            e.skips = skips;
            assert_eq!(e.reuse(&work(rust, 10, 7, 0)), Reuse::Retry, "misses before it: {skips}");
        }
        e.skips = SKIP_RETRIES;
        assert_eq!(e.reuse(&work(rust, 10, 7, 0)), Reuse::Yes, "held once it keeps running out");
        assert_eq!(e.reuse(&work(rust, 11, 7, 0)), Reuse::FileChanged, "and parsed again when it changes");
    }

    #[test]
    fn a_changed_pack_or_another_pack_claiming_the_path_parses_the_file_again() {
        let (html, angular) = (Lang::named("html").unwrap(), Lang::named("angular").unwrap());
        let cached = entry(html, html.pack().fingerprint());
        assert_eq!(cached.reuse(&work(html, 10, 7, 0)), Reuse::Yes);
        assert_eq!(cached.reuse(&work(html, 11, 7, 0)), Reuse::FileChanged);
        // The pack was edited, reinstalled or upgraded: same bytes on disk, a new fingerprint.
        let stale = entry(html, format!("html@0.0.1+{}", "0".repeat(12)));
        assert_eq!(stale.reuse(&work(html, 10, 7, 0)), Reuse::PackChanged);
        // `x.component.html` was HTML's and an Angular pack now claims it.
        assert_eq!(cached.reuse(&work(angular, 10, 7, 0)), Reuse::PackChanged);
        // An index written before entries named their pack is read again, not trusted.
        assert_eq!(entry(html, String::new()).reuse(&work(html, 10, 7, 0)), Reuse::PackChanged);
    }
}
