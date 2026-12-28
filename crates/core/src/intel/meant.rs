//! What the way a name is written says of the declarations it can be: on its own, after a dot, as the label of a
//! field; and what stands before the dot.

use std::path::Path;

use super::deps::{self, plain};
use super::index::{Index, Shared};
use super::lang::Lang;
use super::peek::{Spot, Why, ends_in_access, fits, is_reached_on_a_part, names_a_part};
use super::shortcuts;
use super::symbols::{Kind, Symbol, is_a_key};

/// The most types a literal's label is looked for in.
const MOST_OWNERS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    Alone,
    /// After a dot, or the label of a field or an argument.
    AsPart,
    /// By a path (`fold::plan`), or nobody said where it was pressed.
    Unknown,
}

pub struct Meant<'a> {
    name: &'a str,
    on: Option<String>,
    /// The types and values that can be, by the names they are declared under. For a literal's label the types that one
    /// extends too.
    owners: Vec<String>,
    written: Written,
    /// It labels a field of a value written out, and `on` is that value's type: `Title` in `Page{Title: t}`.
    of_a_literal: bool,
    /// The imports that make what stands before the dot a module: `time` in `time.Time`.
    module: Vec<Shared>,
    /// Those give whatever a file exports, a class too: `const User = require('./user')`.
    module_is_a_value: bool,
    /// An import of the file binds the first word of what stands before the dot.
    on_an_import: bool,
    /// The languages whose code can declare a part of what it is (`[conventions] family`).
    family: Option<&'static str>,
    /// On its own, and what every file of the language has.
    built_in: bool,
    /// The word that an import has to bind for it to be a library's: itself, or the first it stands on.
    head: Option<String>,
    /// Nobody said where it was pressed: it may stand on something that was not told.
    unplaced: bool,
    /// The type around it extends another, whose members it may name with nothing before them.
    inherits: bool,
}

impl<'a> Meant<'a> {
    /// `imports` are the import lines of the file `from` under `root`.
    pub fn of(
        root: &Path,
        from: Option<&str>,
        imports: &[impl AsRef<str>],
        name: &'a str,
        on: Option<&str>,
        spot: Option<&Spot>,
    ) -> Self {
        let mut meant = Meant {
            name,
            on: on.map(str::to_string),
            written: Written::Unknown,
            of_a_literal: false,
            owners: Vec::new(),
            module: Vec::new(),
            module_is_a_value: false,
            on_an_import: false,
            family: None,
            built_in: false,
            head: None,
            unplaced: on.is_none() && spot.is_none(),
            inherits: false,
        };
        let Some((from, lang)) = from.and_then(|from| Some((from, Lang::of_path_in(root, from)?))) else {
            return meant;
        };
        meant.family = Some(lang.family());
        let lines = || imports.iter().map(AsRef::as_ref);
        let mut called_alone = false;
        let of_a_part = spot.is_some_and(|spot| is_reached_on_a_part(&spot.text, spot.column as usize));
        if let Some(on) = on.filter(|_| !of_a_part) {
            meant.module = lines_binding(root, lang, from, lines(), on);
        }
        if let Some(spot) = spot
            && let Some(at) = spot.text.get(..spot.column as usize)
            && !at.ends_with("::")
        {
            if on.is_some() {
                meant.written = Written::AsPart;
            }
            if (on.is_none() || meant.is_on_a_module())
                && let Some(text) = plain::source(&root.join(from))
                && let Some(at) = spot.byte_in(&text)
            {
                let tree = super::facts::parse(lang, &text);
                if let Some(on) = on {
                    // `url := parse(x)` hides the import `url`.
                    let facts = super::facts::of(lang, &text, tree.as_ref());
                    if facts.local(head(on), (spot.line, spot.column)).is_some() {
                        meant.module.clear();
                    }
                } else if names_a_part(lang, tree.as_ref(), &text, at, name) {
                    meant.written = Written::AsPart;
                    meant.on = tree.as_ref().and_then(|tree| labels_a_part_of(tree, &text, at, name));
                    meant.of_a_literal = meant.on.is_some();
                    // Java's `assertEquals(a, b)` is a member of the class around it, or an `import static`.
                    called_alone = !ends_in_access(&text[..at])
                        && text[at + name.len()..].trim_start().starts_with('(')
                        && deps::has_bare_members(root, lang);
                } else {
                    meant.written = Written::Alone;
                }
            }
        }
        meant.module_is_a_value = meant.module.iter().any(|line| super::imports::may_bring_a_value(line));
        if let Some(on) = &meant.on {
            let bound: Vec<_> =
                lines().filter_map(|line| super::imports::bindings(from, line)).flatten().collect();
            let last = on.rsplit(['.', ':']).next().unwrap_or(on);
            // `P(title=t)` is a `Page` by `from models import Page as P`.
            let renamed =
                bound.iter().filter(|b| b.local == *on && !matches!(b.name.as_str(), "*" | "default"));
            meant.owners = [last.to_string()].into_iter().chain(renamed.map(|b| b.name.clone())).collect();
            meant.on_an_import =
                meant.is_on_a_module() || !of_a_part && bound.iter().any(|b| b.local == head(on));
        }
        meant.head = match &meant.on {
            Some(on) if !of_a_part || meant.of_a_literal => Some(head(on).to_string()),
            None if meant.written != Written::AsPart || called_alone => Some(name.to_string()),
            _ => None,
        };
        meant.built_in = meant.written == Written::Alone && deps::is_built_in(root, lang, name);
        meant
    }

    /// What it is reached through: what stands before the dot, or the type of the value it labels a field of.
    pub fn on(&self) -> Option<&str> {
        self.on.as_deref()
    }

    /// Takes in what the type of the literal it labels a field of extends, `declared` giving the declarations of a type.
    pub fn with_bases<'s>(&mut self, declared: impl Fn(&str) -> Vec<&'s Symbol>) {
        let mut next = 0;
        while self.of_a_literal && next < self.owners.len().min(MOST_OWNERS) {
            for base in declared(&self.owners[next]).iter().flat_map(|s| s.bases.iter().flatten()) {
                if !self.owners.contains(base) {
                    self.owners.push(base.clone());
                }
            }
            next += 1;
        }
    }

    fn is_on_a_module(&self) -> bool {
        !self.module.is_empty()
    }

    /// Whether the file `path` is one of the module it stands on: `clock/zone.go` for `clock.Zone`, by the import of
    /// `from` that binds `clock`.
    pub fn is_of_its_module(&self, index: &Index, from: &str, path: &str) -> bool {
        // A package of many files is imported as its folder (`example.com/app/clock/v2`).
        let folder = path.rsplit_once('/').map(|(folder, _)| format!("/{folder}"));
        let names_it = |line: &Shared| {
            let written = shortcuts::quoted(line).unwrap_or_default();
            let written = match written.rsplit_once("/v") {
                Some((path, major)) if major.chars().all(|c| c.is_ascii_digit()) => path,
                _ => written,
            };
            folder.as_ref().is_some_and(|folder| written.ends_with(folder))
        };
        self.module.iter().any(names_it) || index.lines_importing(&self.module, from, path).next().is_some()
    }

    /// Whether it can be the declaration `ix` of a file, found there by `why`.
    pub fn can_be(&self, lang: Lang, symbols: &[Symbol], ix: usize, qualified: &str, why: Why) -> bool {
        let part = is_a_part(symbols, ix);
        let of_a_value = is_a_key(symbols, ix);
        let of_an_enum = symbols[ix].kind == Kind::Variant;
        if (part || of_a_value || of_an_enum) && self.family.is_some_and(|family| family != lang.family()) {
            return false;
        }
        // `time.Time` is what the module declares, and no part of a type and nothing of this file's.
        if self.is_on_a_module() && (part && !self.module_is_a_value || of_an_enum || why == Why::SameFile)
            || self.built_in && part && why == Why::Elsewhere
        {
            return false;
        }
        // `Color.RED` is found through its enum, under the name it is imported by too, and a key of an object through
        // that object. With nothing before the dot to go by, a key is one read near by.
        let its_own = || symbols[ix].parent.is_some_and(|p| self.owners.contains(&symbols[p].name));
        // A type of the name may be a field without another: Go's `struct{ User }`.
        if self.of_a_literal && !symbols[ix].kind.is_type() {
            return its_own();
        }
        let through = || its_own() || fits(self.on(), qualified);
        let near = why < Why::Elsewhere;
        match self.on() {
            None => near || !of_a_value,
            Some(_) if of_an_enum => self.on_an_import || through(),
            Some(_) if of_a_value => through() && (near || self.on_an_import),
            Some(_) => true,
        }
    }

    /// Takes in where it was pressed among the declarations of its file.
    pub fn with_types_around(&mut self, root: &Path, from: &str, symbols: &[Symbol], spot: Option<&Spot>) {
        let around = |s: &&Symbol| spot.is_some_and(|spot| s.kind.has_bases() && s.contains(spot.line));
        self.inherits = self.on.is_none()
            && symbols.iter().filter(around).any(|s| s.bases.as_ref().is_none_or(|b| !b.is_empty()))
            && Lang::of_path_in(root, from).is_some_and(|lang| deps::has_bare_members(root, lang));
    }

    /// Whether an import of the file `from`, whose own declarations are `symbols`, says that it is a library's.
    /// `theirs` as in `deps::is_a_library_s`.
    pub fn is_a_library_s<'s>(
        &self,
        root: &Path,
        from: &str,
        symbols: &[Symbol],
        spot: Option<&Spot>,
        theirs: impl Fn() -> Vec<&'s str>,
    ) -> bool {
        let Some(head) = &self.head else { return false };
        let Some(text) = plain::source(&root.join(from)) else { return false };
        let on_it = self.on.is_some() && !self.of_a_literal;
        let line = spot.map(|spot| spot.line);
        if !deps::is_a_library_s(&deps::Head { root, from, text: &text, name: head, line, on_it }, theirs) {
            return false;
        }
        // What the file declares again itself hides what it imports: at its top, or in the function around. What was
        // pressed may be a declaration too.
        let line = |sym: &Symbol| text.lines().nth(sym.line as usize - 1).unwrap_or_default();
        let pressed = |sym: &Symbol| {
            spot.is_some_and(|spot| {
                spot.line == sym.line && spot.text.find(head) == Some(spot.column as usize)
            })
        };
        let bare_members =
            Lang::of_path_in(root, from).is_some_and(|lang| deps::has_bare_members(root, lang));
        let of_the_type_around = |sym: &Symbol| {
            let around = sym.parent.and_then(|p| symbols.get(p)).filter(|_| bare_members);
            around.zip(spot).is_some_and(|(ty, spot)| ty.contains(spot.line))
        };
        let again = |sym: &Symbol| {
            sym.name == *head
                && (sym.parent.is_none() || pressed(sym) || of_the_type_around(sym))
                && sym.kind != Kind::Impl
                && !(sym.kind == Kind::Constant && super::imports::may_bring_a_value(line(sym)))
        };
        let hidden = |spot: &Spot| {
            let lang = Lang::of_path_in(root, from)?;
            let facts = super::facts::of(lang, &text, super::facts::parse(lang, &text).as_ref());
            facts.local(head, (spot.line, spot.column)).map(|_| ())
        };
        !symbols.iter().any(again) && spot.and_then(hidden).is_none()
    }

    /// Whether an import that says it is a library's rules out the declaration `ix`.
    pub fn is_only_a_library_s(&self, symbols: &[Symbol], ix: usize) -> bool {
        let builds = symbols[ix].parent.is_some_and(|p| symbols[p].name == symbols[ix].name);
        !((self.unplaced || self.inherits) && is_a_part(symbols, ix) && !builds)
    }

    /// Whether it sorts below what else the same evidence finds: a field where the name stands alone, a function of
    /// its own where the name is a part of something.
    pub fn less_likely(&self, symbols: &[Symbol], ix: usize) -> bool {
        match self.written {
            Written::Alone => is_a_part(symbols, ix),
            Written::AsPart => {
                !self.on_an_import && symbols[ix].parent.is_none() && symbols[ix].kind != Kind::Method
            }
            Written::Unknown => false,
        }
    }

    /// Whether a declaration of it is only the file's own name for what it imports: `const x = require('x')`.
    pub fn is_an_import(&self, path: &str, sym: &Symbol, imports: &[impl AsRef<str>]) -> bool {
        sym.kind == Kind::Constant
            && sym.parent.is_none()
            && imports.iter().any(|line| {
                let bound = super::imports::binds(path, line.as_ref());
                bound.is_some_and(|all| all.iter().any(|b| b == self.name))
            })
    }
}

/// The import `lines` of the file `from` that bind `on` to a module: a library's, or the project's own.
fn lines_binding<'a>(
    root: &Path,
    lang: Lang,
    from: &str,
    lines: impl Iterator<Item = &'a str> + Clone,
    on: &str,
) -> Vec<Shared> {
    let whole = |b: super::imports::Binding| b.name == "*" && b.local == on;
    let own =
        |line: &&str| super::imports::bindings(from, line).is_some_and(|all| all.into_iter().any(whole));
    let mut all: Vec<&str> = lines.clone().filter(own).collect();
    // `use TypeInner as Ti` renames a type.
    if !(lang.pack().manifest.conventions.types_capitalised && on.starts_with(char::is_uppercase)) {
        all.extend(deps::lines_binding(root, lang, lines, on));
    }
    all.into_iter().map(Into::into).collect()
}

/// The first word of a path: `os` in `os.path`.
fn head(on: &str) -> &str {
    on.split(['.', ':']).next().unwrap_or(on)
}

/// The type of the value whose field the label at `at` is: `web.Page` in `web.Page{Title: t}` and `Page(title: t)`.
/// `None` where none is written, and for the label of an argument.
fn labels_a_part_of(tree: &tree_sitter::Tree, text: &str, at: usize, name: &str) -> Option<String> {
    let after = text.get(at + name.len()..)?.trim_start();
    if ends_in_access(text.get(..at)?) || !after.starts_with([':', '=']) {
        return None;
    }
    let mut node = tree.root_node().descendant_for_byte_range(at, at + 1)?;
    while !text.get(node.start_byte()..)?.starts_with(['{', '(']) {
        node = node.parent()?;
    }
    let opens = node.start_byte();
    while node.start_byte() == opens {
        node = node.parent()?;
    }
    // `return { … }` starts with a word of the language.
    if node.child(0)?.end_byte() > opens || !node.child(0)?.is_named() {
        return None;
    }
    let written = text.get(node.start_byte()..opens)?.trim_end();
    let of = written.split(['<', '[']).next()?.trim_end_matches("::");
    let last = of.rsplit(['.', ':']).next()?;
    let is_a_path = of.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':'));
    let is_a_type = text[opens..].starts_with('{') || last.starts_with(char::is_uppercase);
    (is_a_path && is_a_type && !matches!(last, "" | "Self")).then(|| of.to_string())
}

/// A field or a method of a type.
fn is_a_part(symbols: &[Symbol], ix: usize) -> bool {
    match symbols[ix].kind {
        Kind::Method => true,
        Kind::Field => !is_a_key(symbols, ix) && symbols[ix].parent.is_some(),
        _ => false,
    }
}
