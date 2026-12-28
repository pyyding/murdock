//! What a file declares, and every name it mentions.
//!
//! Two passes over one parse tree. The **declarations** come from a query per language —
//! the grammars' own `tags.scm` is the starting point, with the holes a review falls into
//! filled in (a Java field, a Rust `const`, an Angular `export const`). The **mentions** come
//! from walking the tree for identifier leaves, which needs no query and no language rules:
//! a name is a name in every grammar, and whether it resolves to the declaration we started
//! from is a question this module never claims to answer.
//!
//! Nesting is computed from byte ranges, not from the query: a declaration inside another
//! one's span is its child, which is how `Git.show_file` and `BookService.reload` get their
//! qualified names without a language-specific rule for what may contain what.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tree_sitter::{Node, QueryCursor, StreamingIterator};

use super::lang::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Function,
    /// A function declared inside a class, trait, interface or `impl`.
    Method,
    Class,
    Interface,
    Struct,
    Trait,
    Enum,
    Variant,
    /// `impl Foo` — not a declaration a reader looks up, but the container that makes the
    /// methods inside it `Foo.bar`.
    Impl,
    Type,
    Field,
    Constant,
    Module,
    Macro,
    /// Declared on the spot, inside another declaration. The index holds none.
    Variable,
    /// Only a word, of which no more is known (`intel::word`). The index holds none.
    Word,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Function => "fn",
            Kind::Method => "method",
            Kind::Class => "class",
            Kind::Interface => "interface",
            Kind::Struct => "struct",
            Kind::Trait => "trait",
            Kind::Enum => "enum",
            Kind::Variant => "variant",
            Kind::Impl => "impl",
            Kind::Type => "type",
            Kind::Field => "field",
            Kind::Constant => "const",
            Kind::Module => "mod",
            Kind::Macro => "macro",
            Kind::Variable => "variable",
            Kind::Word => "word",
        }
    }

    /// Two patterns can name the same node — `const f = () => {}` is both a constant and a
    /// function — and the more specific kind wins whichever order the matches arrive in.
    fn rank(self) -> u8 {
        match self {
            Kind::Constant => 0,
            Kind::Field | Kind::Variant => 1,
            Kind::Impl => 2,
            _ => 3,
        }
    }

    /// A type of any language's spelling: what a signature names and a value is made from.
    pub fn is_type(self) -> bool {
        matches!(self, Kind::Class | Kind::Struct | Kind::Interface | Kind::Trait | Kind::Enum | Kind::Type)
    }

    /// A declaration that can extend or implement another, and whose body holds methods rather than free functions.
    pub fn has_bases(self) -> bool {
        matches!(self, Kind::Class | Kind::Interface | Kind::Struct | Kind::Trait | Kind::Enum | Kind::Impl)
    }
}

/// One declaration, with the lines it spans and the declaration it sits inside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: Kind,
    /// 1-based first and last line of the whole declaration, the body included.
    pub start: u32,
    pub end: u32,
    /// 1-based line the name itself is written on — where a reader wants to land.
    pub line: u32,
    /// Index into the file's symbol list of the declaration this one sits in.
    pub parent: Option<usize>,
    /// The types it extends or implements, by bare name (`Base`, not `a.b.Base<T>`), as the
    /// language pack's `@base` captures name them. `None` when the pack names no bases at all —
    /// then nothing is known either way — and empty when it does and this one has none.
    // Never skipped when empty: the index cache is postcard, which has no field names to miss.
    pub bases: Option<Vec<String>>,
    /// Where its body starts — 1-based line, 0-based byte column — as the syntax tree has it:
    /// what comes before is its header (parameters, return type, bases) in any language, `{`,
    /// `=`, `=>` or `:` alike. `None` for a declaration with no body (an abstract method).
    pub body: Option<(u32, u32)>,
}

impl Symbol {
    pub fn contains(&self, line: u32) -> bool {
        self.start <= line && line <= self.end
    }
}

/// `Api.reload` — the name with the containers it sits in, outermost first.
pub fn qualified(symbols: &[Symbol], ix: usize) -> String {
    let mut parts = Vec::new();
    let mut at = Some(ix);
    while let Some(i) = at {
        let Some(sym) = symbols.get(i) else { break };
        parts.push(sym.name.as_str());
        at = sym.parent;
        // A file with a cycle in its parents cannot exist, but a bad index must not hang.
        if parts.len() > 16 {
            break;
        }
    }
    parts.reverse();
    parts.join(".")
}

/// Whether it is a key of an object a file declares at its top: `home` in `const routes = { home: '/' }`.
pub fn is_a_key(symbols: &[Symbol], ix: usize) -> bool {
    let mut at = &symbols[ix];
    while at.kind == Kind::Field
        && let Some(parent) = at.parent
    {
        at = &symbols[parent];
        if at.kind == Kind::Constant {
            return true;
        }
    }
    false
}

/// The innermost declaration covering `line`, if any. A field declared where a method writes it (`this.size = 1` in a
/// constructor) covers none: the line is the method's. Nor does a key on the line its object starts on, as in
/// `const check = make({ max: 5 })`.
pub fn at_line(symbols: &[Symbol], line: u32) -> Option<usize> {
    let in_a_method = |s: &Symbol| {
        let holds = |m: &Symbol| {
            m.kind == Kind::Method
                && m.parent == s.parent
                && m.end >= s.end
                && m.body.is_some_and(|(line, _)| line <= s.start)
        };
        s.kind == Kind::Field && symbols.iter().any(holds)
    };
    let on_its_objects_line = |(ix, s): (usize, &Symbol)| {
        s.parent.is_some_and(|p| symbols[p].start == s.start) && is_a_key(symbols, ix)
    };
    symbols
        .iter()
        .enumerate()
        .filter(|&(ix, s)| s.contains(line) && !in_a_method(s) && !on_its_objects_line((ix, s)))
        .max_by_key(|(_, s)| (s.start, std::cmp::Reverse(s.end)))
        .map(|(ix, _)| ix)
}

/// How a name is written where it was found. Not what it *means* — no rule here resolves a
/// name to a declaration — but the shape of the syntax around it, which is the difference
/// between a call and a word inside a comment and is the strongest cheap signal a ranker has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// A word inside text an editor would not call code: an HTML body, an attribute value.
    Text,
    /// Nothing below fits: an argument, a bare reference, a name in a comment.
    Other,
    /// Read or written as a member of something: `x.name`, `this.name`.
    Field,
    /// In an `import` / `use` / `#include` line.
    Import,
    /// Used where a type belongs.
    Type,
    /// `new Foo()`.
    Construction,
    /// Called: `foo()`, `x.foo()`, `foo!()`.
    Call,
    /// Called, and the result compared: `slugify(label) === fieldName`. When what changed is
    /// what a function *returns*, a use that compares the return value against something
    /// already stored is the one that breaks — and it looks exactly like every other call.
    Comparison,
    /// This is where the name is declared.
    Declaration,
}

impl Shape {
    pub fn label(self) -> &'static str {
        match self {
            Shape::Text => "text",
            Shape::Other => "reference",
            Shape::Field => "member",
            Shape::Import => "import",
            Shape::Type => "type",
            Shape::Construction => "construction",
            Shape::Call => "call",
            Shape::Comparison => "compared-result call",
            Shape::Declaration => "declaration",
        }
    }
}

/// One place a name is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Occurrence {
    pub line: u32,
    pub shape: Shape,
}

/// Every name a file writes down, each with the places it appears. One entry per name and
/// line: a name written twice on one line is one occurrence, under the stronger shape.
pub type Mentions = HashMap<String, Vec<Occurrence>>;

/// One file, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    pub symbols: Vec<Symbol>,
    pub mentions: Mentions,
    /// The text of every line that names a module — `import`, `use`, `package` — trimmed. A
    /// file that names another file's module is a file whose mentions of that module's
    /// declarations are worth more than a name match alone: the one piece of resolution
    /// available without a compiler.
    pub imports: Vec<String>,
    /// It ran past its budget (`pack::budget`), now or before (`slow`), or the parser would not start, so this
    /// holds nothing.
    pub abandoned: bool,
}

/// Parse `text` as `lang`: what it declares and what it mentions. A file the parser cannot
/// read at all comes back empty rather than failing — a review still shows, with a hole in it.
pub fn parse(lang: Lang, text: &str) -> Parsed {
    let pack = lang.pack();
    let name = pack.manifest.name.as_str();
    if let Some(words) = &pack.words {
        return words.parse(text);
    }
    if super::slow::is_known(|| declaring(pack), text) {
        return Parsed { abandoned: true, ..Parsed::default() };
    }
    let Some(language) = pack.language() else { return Parsed::default() };
    // Only the parse is timed for a hang: the queries after it are Murdock's own code.
    let tree = super::pack::with_parser(&language, |parser| {
        let _busy = pack.busy(name, super::pack::Timed::Grammar);
        super::pack::parse_within(parser, text, &pack.fingerprint())
    });
    let Some(Some(tree)) = tree else {
        return Parsed { abandoned: tree.is_some(), ..Parsed::default() };
    };
    let root = tree.root_node();
    let Some(symbols) = declarations(pack, root, text) else {
        return Parsed { abandoned: true, ..Parsed::default() };
    };
    let (mentions, imports) = mentions(pack, root, text, &symbols);
    Parsed { symbols, mentions, imports, abandoned: false }
}

/// What the matches over one declaration node said of it.
struct Found {
    kind: Kind,
    /// Written in a method and a part of the type around it: `@def.member`.
    of_type: bool,
    /// One clause of a function (`@def.clause`): the first of a run of them declares it.
    clause: bool,
    /// Of a key of an object (`@def.key`): the span of what the object is the value of, a declaration's or it is none.
    holder: Option<(usize, usize)>,
    line: u32,
    bases: Vec<String>,
    body: Option<(u32, u32)>,
}

/// The most matches a declaration query keeps in flight; past it the oldest are dropped.
const MATCH_LIMIT: u32 = 4096;

/// Its queries are slow apart from its parser (`slow`), whose tree others use too.
fn declaring(pack: &super::pack::Pack) -> String {
    format!("{} declarations", pack.fingerprint())
}

/// The declarations a query names, nested by span.
/// None where they took too long.
fn declarations(pack: &super::pack::Pack, root: Node<'_>, text: &str) -> Option<Vec<Symbol>> {
    let Some(query) = pack.tags_query() else { return Some(Vec::new()) };
    let query = &*query;
    let lines = LineIndex::of(text);
    // Keyed by the declaration's span and name: one `field_declaration` with three
    // declarators is three symbols, and two patterns over one node are one.
    let mut found: HashMap<(usize, usize, String), Found> = HashMap::new();
    // A pack that captures `@base` anywhere says what every type of its extends.
    let names_bases = query.capture_names().contains(&"base");
    let mut cursor = QueryCursor::new();
    cursor.set_match_limit(MATCH_LIMIT);
    let bytes = text.as_bytes();
    let mut deadline = super::pack::Deadline::start();
    let mut check = |_: &tree_sitter::QueryCursorState| deadline.check();
    let options = tree_sitter::QueryCursorOptions::new().progress_callback(&mut check);
    let mut matches = cursor.matches_with_options(query, root, bytes, options);
    while let Some(m) = matches.next() {
        let mut name: Option<Node> = None;
        let mut def: Option<(Node, Kind)> = None;
        let mut bases: Vec<String> = Vec::new();
        let (mut of_type, mut clause) = (false, false);
        let mut holder = None;
        for cap in m.captures() {
            let capture = &query.capture_names()[cap.index as usize];
            // `@def.<kind>` is Murdock's spelling; `@definition.<kind>` is a stock `tags.scm`'s.
            match capture.strip_prefix("def.").or_else(|| capture.strip_prefix("definition.")) {
                Some("member") => {
                    def = Some((cap.node, Kind::Field));
                    of_type = true;
                }
                Some("clause") => {
                    def = Some((cap.node, Kind::Function));
                    clause = true;
                }
                Some("key") => {
                    def = Some((cap.node, Kind::Field));
                    let through = &pack.manifest.conventions.keys_through;
                    let mut above = std::iter::successors(cap.node.parent(), |n| n.parent());
                    let Some(at) = above.find(|n| !through.iter().any(|k| k == n.kind())) else { continue };
                    holder = Some((at.start_byte(), at.end_byte()));
                }
                Some(kind) => def = kind_of(kind).map(|k| (cap.node, k)),
                None if *capture == "name" => name = Some(cap.node),
                None if *capture == "base" => {
                    if let Some(b) = cap.node.utf8_text(bytes).ok().and_then(base_name) {
                        bases.push(b);
                    }
                }
                None => {}
            }
        }
        let (Some(name), Some((def, kind))) = (name, def) else { continue };
        let Ok(text) = name.utf8_text(bytes) else { continue };
        let key = (def.start_byte(), def.end_byte(), text.to_string());
        let line = name.start_position().row as u32 + 1;
        let body =
            body_of(def).map(|b| (b.start_position().row as u32 + 1, b.start_position().column as u32));
        let slot = found.entry(key).or_insert(Found {
            kind,
            of_type,
            clause,
            holder,
            line,
            bases: Vec::new(),
            body,
        });
        // Another pattern may declare it whatever holds it: a function.
        slot.holder = slot.holder.filter(|_| holder.is_some());
        if kind.rank() > slot.kind.rank() {
            (slot.kind, slot.line) = (kind, line);
        }
        for b in bases {
            if !slot.bases.contains(&b) {
                slot.bases.push(b);
            }
        }
    }
    drop(matches);
    if deadline.ran_out(&declaring(pack), text) {
        tracing::warn!(target: "murdock::intel", "{}: declaration query past its budget, left plain", pack.manifest.name);
        return None;
    }
    if cursor.did_exceed_match_limit() {
        tracing::warn!(target: "murdock::intel", "{}: declaration query stopped past its match limit; kept what matched", pack.manifest.name);
    }
    let held: HashSet<(usize, usize)> = found
        .iter()
        .filter(|(_, f)| f.kind == Kind::Constant)
        .map(|((start, end, _), _)| (*start, *end))
        .collect();
    found.retain(|_, f| f.holder.is_none_or(|h| held.contains(&h)));
    // Outermost first, by byte: what one line holds nests as what many do.
    let mut found: Vec<_> = found.into_iter().collect();
    found.sort_by(|((start, end, name), f), ((s, e, n), g)| {
        (start, std::cmp::Reverse(end), f.line, name).cmp(&(s, std::cmp::Reverse(e), g.line, n))
    });
    let mut symbols: Vec<Symbol> = Vec::with_capacity(found.len());
    let mut stack: Vec<(usize, (usize, usize))> = Vec::new();
    // Of each declaration, `None` for the file itself: the last one right inside it, where that was a clause.
    let mut last_clause: HashMap<Option<usize>, (String, usize)> = HashMap::new();
    for ((start, end, name), Found { kind, of_type, clause, line, bases, body, .. }) in found {
        let ix = symbols.len();
        // `Two, Three = 2, 3` is one node with two names, neither inside the other.
        while stack.last().is_some_and(|&(_, span)| span.1 <= start || span == (start, end)) {
            stack.pop();
        }
        let mut parent = stack.last().map(|&(ix, _)| ix);
        while of_type && let Some(p) = parent.filter(|&p| !symbols[p].kind.has_bases()) {
            parent = symbols[p].parent;
        }
        let before = last_clause.remove(&parent).filter(|(before, _)| clause && *before == name);
        if clause {
            last_clause.insert(parent, (name.clone(), before.as_ref().map_or(ix, |(_, first)| *first)));
        }
        if let Some((_, first)) = before {
            stack.push((first, (start, end)));
            continue;
        }
        symbols.push(Symbol {
            name,
            kind,
            start: lines.of_byte(start),
            end: lines.of_byte(end.saturating_sub(1)),
            line,
            parent,
            bases: (names_bases && kind.has_bases()).then_some(bases),
            body,
        });
        if let Some(parent) = symbols[ix].parent
            && symbols[ix].kind == Kind::Function
            && symbols[parent].kind.has_bases()
        {
            symbols[ix].kind = Kind::Method;
        }
        stack.push((ix, (start, end)));
    }
    Some(symbols)
}

/// The body of a declaration node: the grammar's `body` field, or a child that is a body or a
/// block (Kotlin's `function_body`, `class_body`), looked for on the node and one level in, so
/// `const f = () => {…}` finds the arrow function's. Every grammar Murdock reads names it one of
/// these ways.
fn body_of(def: Node<'_>) -> Option<Node<'_>> {
    fn own<'t>(n: Node<'t>) -> Option<Node<'t>> {
        n.child_by_field_name("body").or_else(|| {
            let mut cursor = n.walk();
            n.named_children(&mut cursor).find(|c| {
                let k = c.kind();
                k.ends_with("body") || k == "block" || k == "declaration_list"
            })
        })
    }
    own(def).or_else(|| {
        let mut cursor = def.walk();
        def.named_children(&mut cursor).find_map(own)
    })
}

/// A base as written — `b.Base<T>`, `Base(x)`, `crate::fmt::Display`, `Sup + 'a` — by the name
/// the rest of the repository declares it under: `Base`, `Display`. Every grammar writes a
/// qualified, generic or invoked type with these marks, so nothing here is one language's.
fn base_name(text: &str) -> Option<String> {
    let head = text.split(['<', '(', '[', '{', ' ', '\n']).next().unwrap_or(text);
    let bare = head
        .rsplit(['.', ':'])
        .next()
        .unwrap_or(head)
        .trim_matches(|c: char| !(c.is_alphanumeric() || c == '_'));
    (!bare.is_empty()).then(|| bare.to_string())
}

/// Byte offset to 1-based line, in one pass over the file rather than one per symbol.
struct LineIndex(Vec<usize>);

impl LineIndex {
    fn of(text: &str) -> Self {
        let mut starts = vec![0usize];
        starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        Self(starts)
    }

    fn of_byte(&self, at: usize) -> u32 {
        self.0.partition_point(|&s| s <= at) as u32
    }
}

/// Every identifier leaf in the tree, with the shape of the syntax around it, and the text of
/// every import line. The rule for what is a name is the same in every grammar — a leaf whose
/// node kind ends in `identifier` — which is why this needs no query: `field_identifier`,
/// `type_identifier`, `property_identifier` and plain `identifier` are all somebody's name.
fn mentions(
    pack: &super::pack::Pack,
    root: Node<'_>,
    text: &str,
    symbols: &[Symbol],
) -> (Mentions, Vec<String>) {
    let mut out: Mentions = HashMap::new();
    let mut imports: Vec<String> = Vec::new();
    let bytes = text.as_bytes();
    let mut cursor = root.walk();
    // The nodes around the one the cursor is on, outermost first. `Node::parent` looks for a node from the root
    // down again: asked of every name, that was a third of the time an index took.
    let mut around: Vec<Around> = Vec::new();
    let mut down = true;
    loop {
        if down {
            let node = cursor.node();
            #[cfg(test)]
            assert_eq!(node.parent(), around.last().map(|a| a.node), "the nodes around {node:?}");
            let kind = node.kind();
            let import = is_import(kind);
            if (import && is_statement(&around) || is_require(node, bytes))
                && let Ok(line) = node.utf8_text(bytes)
            {
                imports.push(super::imports::kept(line));
            }
            if node.child_count() == 0 {
                if kind.ends_with("identifier") || kind == "tag_name" || kind == "attribute_name" {
                    if let Ok(name) = node.utf8_text(bytes) {
                        push(&mut out, name, node.start_position().row as u32 + 1, shape_of(node, &around));
                    }
                } else if pack.manifest.text_nodes.iter().any(|t| t == kind) {
                    // A template's names can live inside text the grammar hands back whole: to
                    // the HTML grammar `(click)="save()"` and `{{ user.name }}` are one node
                    // each, and a renamed component method is exactly the caller a review must
                    // find. The pack names the node kinds that hold such text.
                    if let Ok(run) = node.utf8_text(bytes) {
                        words(&mut out, run, node.start_position().row as u32 + 1);
                    }
                }
            }
            if cursor.goto_first_child() {
                around.push(Around { node, import });
                continue;
            }
        }
        if cursor.goto_next_sibling() {
            down = true;
            continue;
        }
        if !cursor.goto_parent() {
            break;
        }
        around.pop();
        down = false;
    }
    // The declaration itself is a mention of its own name, and the one shape the tree cannot
    // be asked for: `reload` in `reload() {}` is a `property_identifier` like any other.
    for sym in symbols {
        if let Some(found) = out.get_mut(&sym.name)
            && let Some(at) = found.iter_mut().find(|o| o.line == sym.line)
        {
            at.shape = Shape::Declaration;
        }
    }
    (out, imports)
}

/// Every import statement of a file, whole and unclipped, outermost first: what
/// `intel::deps` reads to learn which library a name came from. A multi-line import is one
/// statement here, as the grammar sees it.
pub fn import_statements(lang: Lang, text: &str) -> Vec<String> {
    imports_within(lang, text).into_iter().map(|(statement, _)| statement).collect()
}

/// The same, each with the first and last line of the function or module it is written in, where that is not the file.
pub fn imports_within(lang: Lang, text: &str) -> Vec<(String, Option<(u32, u32)>)> {
    if let Some(words) = &lang.pack().words {
        return words.import_lines(text).into_iter().map(|(_, said)| (said.to_string(), None)).collect();
    }
    let within = |node: Node| {
        let around = std::iter::successors(node.parent(), |n| n.parent())
            .find(|n| n.kind().contains("function") || n.kind().contains("method") || n.kind() == "mod_item");
        Some((node.utf8_text(text.as_bytes()).ok()?.trim().to_string(), around.map(lines_of)))
    };
    each_import(lang, text, within)
}

/// The first and last line of each.
pub(super) fn import_lines(lang: Lang, text: &str) -> Vec<(u32, u32)> {
    if let Some(words) = &lang.pack().words {
        return words.import_lines(text).into_iter().map(|(line, _)| (line, line)).collect();
    }
    each_import(lang, text, |node| Some(lines_of(node)))
}

fn lines_of(node: Node) -> (u32, u32) {
    (node.start_position().row as u32 + 1, node.end_position().row as u32 + 1)
}

fn each_import<T>(lang: Lang, text: &str, of: impl Fn(Node) -> Option<T>) -> Vec<T> {
    let Some(tree) = super::facts::parse(lang, text) else { return Vec::new() };
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut cursor = tree.root_node().walk();
    let mut down = true;
    loop {
        if down {
            let node = cursor.node();
            let import = is_import(node.kind()) && node.kind() != "package_declaration";
            if import || is_require(node, bytes) {
                out.extend(of(node));
                down = false;
            }
        }
        if down && cursor.goto_first_child() {
            continue;
        }
        if cursor.goto_next_sibling() {
            down = true;
            continue;
        }
        if !cursor.goto_parent() {
            break;
        }
        down = false;
    }
    out
}

fn is_import(kind: &str) -> bool {
    // Every grammar's spelling: `import_*` (TS, Java, Python, Kotlin, Swift, Go), Rust's
    // `use_declaration`, PHP's `namespace_use_declaration`, C#'s `using_directive`.
    kind.contains("import")
        || kind.contains("use_declaration")
        || kind == "using_directive"
        || kind == "package_declaration"
}

/// CommonJS's import, which the grammar calls a declaration or a call: `const { total } =
/// require("./total")`, `var x = require('x')`, `require('./setup')`.
fn is_require(node: Node<'_>, bytes: &[u8]) -> bool {
    let call = |n: Node<'_>| {
        n.kind() == "call_expression"
            && n.child_by_field_name("function").is_some_and(|f| f.utf8_text(bytes) == Ok("require"))
            && n.child_by_field_name("arguments").is_some_and(|a| {
                a.named_child_count() == 1 && a.named_child(0).is_some_and(|s| s.kind() == "string")
            })
    };
    match node.kind() {
        "lexical_declaration" | "variable_declaration" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor).any(|d| {
                d.kind() == "variable_declarator" && d.child_by_field_name("value").is_some_and(call)
            })
        }
        "expression_statement" => node.named_child(0).is_some_and(call),
        _ => false,
    }
}

/// An import node that is a statement of its own, not a piece of one: TypeScript's
/// `import_clause` (`{type Metrics, metrics}`) and Python's `aliased_import` lose the path
/// that says where their words come from, and a bare word read as a path named another
/// package's `metrics.ts` (social-app, 2026-12-15). A statement inside a list of them stays
/// (Kotlin's `import_list`, Go's `import (…)` specs), as does the list.
fn is_statement(around: &[Around<'_>]) -> bool {
    around.last().is_none_or(|p| !p.import || p.node.kind().ends_with("_list"))
}

/// A node the walk is inside, and whether it is an import.
struct Around<'t> {
    node: Node<'t>,
    import: bool,
}

/// The syntax around one identifier, read from the nodes it stands in (`around`, the nearest last). Every arm
/// is a guess a compiler would not need to make; none of them is load-bearing on its own.
fn shape_of(node: Node<'_>, around: &[Around<'_>]) -> Shape {
    let kind = node.kind();
    let Some(&Around { node: parent, .. }) = around.last() else { return Shape::Other };
    if around.iter().rev().take(5).any(|at| at.import) {
        return Shape::Import;
    }
    let pk = parent.kind();
    if matches!(pk, "new_expression" | "object_creation_expression") {
        return Shape::Construction;
    }
    if is_called(node, around) {
        return if compared(around) { Shape::Comparison } else { Shape::Call };
    }
    if kind == "type_identifier" || pk.contains("type_") || pk.ends_with("_type") {
        return Shape::Type;
    }
    if matches!(pk, "field_access" | "member_expression" | "field_expression" | "scoped_identifier") {
        return Shape::Field;
    }
    Shape::Other
}

/// Whether the call that is last of `around` has its result compared with something. Three levels is
/// enough for `f(x) === y`, `!f(x)` and `a && f(x) == b`; deeper than that the connection is
/// too loose to claim.
fn compared(around: &[Around<'_>]) -> bool {
    const OPS: [&str; 8] = ["==", "!=", "===", "!==", "<", ">", "<=", ">="];
    around.iter().rev().take(3).any(|&Around { node, .. }| {
        node.kind().ends_with("binary_expression")
            && node.child_by_field_name("operator").is_some_and(|op| OPS.contains(&op.kind()))
    })
}

/// Whether this identifier is the thing being called, rather than an argument to it or the
/// receiver it is called on.
fn is_called(node: Node<'_>, around: &[Around<'_>]) -> bool {
    let Some(&Around { node: parent, .. }) = around.last() else { return false };
    let named = |field: &str| parent.child_by_field_name(field).map(|n| n.id()) == Some(node.id());
    match parent.kind() {
        "method_invocation" => named("name"),
        "call_expression" | "function_call" => named("function"),
        "macro_invocation" => named("macro"),
        // What a macro is given is loose words: one right before a `(` is called.
        "token_tree" => {
            let next = node.next_sibling().filter(|n| n.kind() == "token_tree");
            next.and_then(|n| n.child(0)).is_some_and(|open| open.kind() == "(")
        }
        // `x.foo()` in the grammars that split the member access out of the call, and `m::foo()`.
        "member_expression" | "field_expression" | "scoped_identifier" => {
            (named("property") || named("field") || parent.kind() == "scoped_identifier" && named("name"))
                && around.iter().rev().nth(1).is_some_and(|&Around { node: call, .. }| {
                    matches!(call.kind(), "call_expression" | "function_call")
                        && call.child_by_field_name("function").map(|n| n.id()) == Some(parent.id())
                })
        }
        _ => false,
    }
}

/// Identifier-shaped runs of a blob of text, with the line each starts on.
fn words(out: &mut Mentions, run: &str, first_line: u32) {
    let mut line = first_line;
    let mut word = String::new();
    for ch in run.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '$' {
            word.push(ch);
            continue;
        }
        if !word.is_empty() {
            push(out, &std::mem::take(&mut word), line, Shape::Text);
        }
        if ch == '\n' {
            line += 1;
        }
    }
    if !word.is_empty() {
        push(out, &word, line, Shape::Text);
    }
}

pub(super) fn push(out: &mut Mentions, name: &str, line: u32, shape: Shape) {
    if name.is_empty() || name.len() > 128 {
        return;
    }
    let Some(found) = out.get_mut(name) else {
        out.insert(name.to_string(), vec![Occurrence { line, shape }]);
        return;
    };
    match found.last_mut() {
        Some(last) if last.line == line => last.shape = last.shape.max(shape),
        _ => found.push(Occurrence { line, shape }),
    }
}

/// The kinds of thing that may be declared, as a file writes them.
pub(super) const KINDS: &[(&str, Kind)] = &[
    ("function", Kind::Function),
    // A stock `tags.scm` (Ruby's, Python's, Go's) names methods itself.
    ("method", Kind::Method),
    ("class", Kind::Class),
    ("interface", Kind::Interface),
    ("struct", Kind::Struct),
    ("trait", Kind::Trait),
    ("enum", Kind::Enum),
    ("variant", Kind::Variant),
    ("impl", Kind::Impl),
    ("type", Kind::Type),
    ("field", Kind::Field),
    ("constant", Kind::Constant),
    ("module", Kind::Module),
    ("macro", Kind::Macro),
];

pub(super) fn kind_of(name: &str) -> Option<Kind> {
    KINDS.iter().find(|(called, _)| *called == name).map(|(_, kind)| *kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(name: &str) -> Lang {
        Lang::named(name).expect("a pack of that name")
    }

    fn at(parsed: &Parsed, name: &str) -> Vec<(u32, Shape)> {
        parsed.mentions.get(name).map(|o| o.iter().map(|o| (o.line, o.shape)).collect()).unwrap_or_default()
    }

    fn named(lang: Lang, src: &str) -> Vec<(String, &'static str, u32, u32)> {
        let parsed = parse(lang, src);
        parsed
            .symbols
            .iter()
            .enumerate()
            .map(|(ix, s)| (qualified(&parsed.symbols, ix), s.kind.label(), s.start, s.end))
            .collect()
    }

    /// A declaration's header ends where the tree starts its body, however the language opens
    /// one: `{`, an expression body's `=`, an arrow's `=>`.
    #[test]
    fn the_header_ends_where_the_body_starts() {
        let cases: &[(&str, &str, &str, (u32, u32))] = &[
            ("kotlin", "class A {\n    fun f(x: Req): Res = svc.make(x)\n}\n", "f", (2, 23)),
            ("kotlin", "class Dto(val kind: Kind) {\n}\n", "Dto", (1, 26)),
            ("typescript", "const f = (x: Req): Res => make(x);\n", "f", (1, 27)),
            ("java", "class A {\n  Res f(Req x)\n  {\n  }\n}\n", "f", (3, 2)),
            ("rust", "fn f(x: Req) -> Res where Res: Clone {\n}\n", "f", (1, 37)),
            ("swift", "func f(x: Req) -> Res {\n}\n", "f", (1, 22)),
        ];
        for (name, src, sym, at) in cases {
            let parsed = parse(lang(name), src);
            let s =
                parsed.symbols.iter().find(|s| s.name == *sym).unwrap_or_else(|| panic!("{name}: no {sym}"));
            assert_eq!(s.body, Some(*at), "{name}: {sym}");
        }
    }

    /// Each indexed language's pack names what a type extends, by its bare name, and says so
    /// (an empty list) for a type that extends nothing.
    #[test]
    fn every_language_names_what_a_type_extends() {
        type Extends = &'static [(&'static str, &'static [&'static str])];
        let cases: &[(&str, &str, Extends)] = &[
            (
                "java",
                "class A extends b.Base<T> implements I, J<K> {}\ninterface I extends L, M {}\n\
                 record R(int x) implements I {}\nenum E implements I {}\nclass P {}\n",
                &[("A", &["Base", "I", "J"]), ("I", &["L", "M"]), ("R", &["I"]), ("E", &["I"]), ("P", &[])],
            ),
            (
                "kotlin",
                "class A(x: Int) : Base(x), I, J<K> { }\ninterface I : L\nobject O : Base() { }\n\
                 class D : I by impl\nclass P\n",
                &[("A", &["Base", "I", "J"]), ("I", &["L"]), ("O", &["Base"]), ("D", &["I"]), ("P", &[])],
            ),
            (
                "swift",
                "class A: Base, P { }\nstruct S: Codable { }\nprotocol P: Z { }\nclass N { }\nextension Outer.X: Q { }\n",
                &[("A", &["Base", "P"]), ("S", &["Codable"]), ("P", &["Z"]), ("N", &[]), ("X", &["Q"])],
            ),
            (
                "rust",
                "impl fmt::Display for A { }\nimpl<T> Foo for Bar<T> { }\ntrait T: Sup + Other { }\n\
                 struct S;\n",
                &[("A", &["Display"]), ("Bar", &["Foo"]), ("T", &["Sup", "Other"]), ("S", &[])],
            ),
            (
                "typescript",
                "class A extends ns.Base<T> implements I, J { }\ninterface I extends L, M<N> { }\n\
                 abstract class B extends A { }\nclass P { }\n",
                &[("A", &["Base", "I", "J"]), ("I", &["L", "M"]), ("B", &["A"]), ("P", &[])],
            ),
            (
                "python",
                "class A(Base, models.Model, Generic[T], metaclass=M):\n    pass\nclass P:\n    pass\n",
                &[("A", &["Base", "Model", "Generic"]), ("P", &[])],
            ),
            ("tsx", "class A extends React.Component<P> { }\n", &[("A", &["Component"])]),
            ("javascript", "class A extends Base { }\nclass B { }\n", &[("A", &["Base"]), ("B", &[])]),
            (
                "csharp",
                "class A : ns.Base<T>, I, J<K> { }\ninterface I : L, M<N> { }\nrecord R(int x) : A(x), I;\nstruct S : I { }\nclass P { }\n",
                &[
                    ("A", &["Base", "I", "J"]),
                    ("I", &["L", "M"]),
                    ("R", &["A", "I"]),
                    ("S", &["I"]),
                    ("P", &[]),
                ],
            ),
            (
                "cpp",
                "class A : public ns::Base, I { };\nstruct P { };\n",
                &[("A", &["Base", "I"]), ("P", &[])],
            ),
            (
                "objc",
                "@interface A : Base <I>\n@end\n@interface P\n@end\n",
                &[("A", &["Base", "I"]), ("P", &[])],
            ),
            ("ruby", "class A < Mod::Base\nend\nclass P\nend\n", &[("A", &["Base"]), ("P", &[])]),
            (
                "php",
                "<?php\nclass A extends Base implements I, \\N\\J { }\ninterface I extends L { }\nclass P { }\n",
                &[("A", &["Base", "I", "J"]), ("I", &["L"]), ("P", &[])],
            ),
            (
                "scala",
                "class A(x: Int) extends Base(x) with I with b.J[K] { }\ntrait I extends L\nobject O extends A(1)\nclass P\n",
                &[("A", &["Base", "I", "J"]), ("I", &["L"]), ("O", &["A"]), ("P", &[])],
            ),
            (
                "groovy",
                "class A extends Base implements I, J { }\ninterface I extends L { }\nclass P { }\n",
                &[("A", &["Base", "I", "J"]), ("I", &["L"]), ("P", &[])],
            ),
        ];
        let mut wrong = Vec::new();
        for (name, src, want) in cases {
            let parsed = parse(lang(name), src);
            for (ty, bases) in *want {
                let sym = parsed
                    .symbols
                    .iter()
                    .find(|s| s.name == *ty)
                    .unwrap_or_else(|| panic!("{name}: no {ty}"));
                let mut got = sym.bases.clone().unwrap_or_else(|| panic!("{name}: {ty} has no bases at all"));
                let mut want: Vec<String> = bases.iter().map(|b| b.to_string()).collect();
                got.sort();
                want.sort();
                if got != want {
                    wrong.push(format!("{name}: {ty} extends {got:?}, not {want:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// What a language can declare at the top of a file and inside a type: `None` where it has no such thing.
    struct Declares {
        lang: &'static str,
        src: &'static str,
        constant: Option<&'static str>,
        variable: Option<&'static str>,
        alias: Option<&'static str>,
        field: Option<&'static str>,
        /// A field written where the object is made: in the constructor or its parameters.
        made: Option<&'static str>,
        member: Option<&'static str>,
        /// What a type asks for and has no body of.
        asked: Option<&'static str>,
        /// The key of an object the file declares.
        key: Option<&'static str>,
    }

    const NONE: Declares = Declares {
        lang: "",
        src: "",
        constant: None,
        variable: None,
        alias: None,
        field: None,
        made: None,
        member: None,
        asked: None,
        key: None,
    };

    /// One table for every language that declares things: a pack that leaves a kind out fails here.
    #[test]
    fn every_language_declares_every_kind_it_has() {
        let web = "export const LIMIT = 1;\nexport var total = 2;\ntype Id = string;\n\
                   class Box { size = 1; constructor(private http: Http, plain: number) {} }\n\
                   enum Color { Red, Blue = 2 }\ninterface Shape { area(): number }\n\
                   const routes = { home: { title: { short: { name: 'a' } } } } as const;\n\
                   function f() { const inner = { local: 1 }; }\n\
                   const all = [{ inner: 1 }], made = use(() => ({ local: 2 }));\n";
        let script = |lang| Declares {
            lang,
            src: web,
            constant: Some("LIMIT"),
            variable: Some("total"),
            alias: Some("Id"),
            field: Some("Box.size"),
            made: Some("Box.http"),
            member: Some("Color.Red Color.Blue"),
            asked: Some("Shape.area"),
            key: Some("routes.home routes.home.title.short.name"),
        };
        let table = [
            script("typescript"),
            script("tsx"),
            Declares {
                lang: "javascript",
                src: "const LIMIT = 1;\nvar total = 2;\nclass Box { size = 1; constructor(plain) { this.http = plain; } }\n\
                      export const routes = { home: { title: 'a' } };\nfunction f() { const inner = { local: 1 }; }\n",
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: None,
                field: Some("Box.size"),
                made: Some("Box.http"),
                member: None,
                asked: None,
                key: Some("routes.home routes.home.title"),
            },
            Declares {
                lang: "go",
                src: "package a\n\nconst LIMIT = 1\n\nvar (\n\ttotal, count = 2, 3\n\t_ Shape = nil\n)\n\ntype Id = string\n\n\
                      type Box struct {\n\tsize, width int\n\t_ int\n}\n\ntype Shape interface {\n\tarea() int\n}\n\n\
                      func f(plain int) {\n\tvar inner = 1\n\tconst local = 2\n}\n",
                constant: Some("LIMIT"),
                variable: Some("total count"),
                alias: Some("Id"),
                field: Some("Box.size Box.width"),
                made: None,
                member: None,
                asked: Some("Shape.area"),
                key: None,
            },
            Declares {
                lang: "rust",
                src: "const LIMIT: u8 = 1;\nstatic total: u8 = 2;\ntype Id = u8;\nstruct Box { size: u8 }\n\
                      enum Color { Red, Blue { deep: u8 } }\ntrait Shape { type Unit; fn area(&self) -> u8; }\n\
                      fn f(plain: u8) { let inner = 1; let local = 2; }\n",
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size"),
                made: None,
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area Shape.Unit"),
                key: None,
            },
            Declares {
                lang: "python",
                src: "LIMIT = 1\ntotal: int = 2\ntype Id = int\nclass Box:\n    size = 1\n    width: int\n\
                      \x20   def __init__(self, plain):\n        self.http = plain\n        inner = 1\n        plain.local = 2\n",
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size Box.width"),
                made: Some("Box.http"),
                member: None,
                asked: None,
                key: None,
            },
            Declares {
                lang: "java",
                src: "class Box { static final int LIMIT = 1; int size; void f(int plain) { int inner = 1, local = 2; } }\n\
                      record Made(int http) {}\nenum Color { Red, Blue(2) }\n@interface Shape { int area() default 1; }\n",
                constant: Some("Box.LIMIT"),
                variable: None,
                alias: None,
                field: Some("Box.size"),
                made: Some("Made.http"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                key: None,
            },
            Declares {
                lang: "kotlin",
                src: "const val LIMIT = 1\nvar total = 2\ntypealias Id = Int\nclass Box(val http: Int) {\n    val size = 1\n}\n\
                      enum class Color(val hex: Int) {\n    Red(1),\n    Blue(2),\n}\ninterface Shape {\n    fun area(): Int\n}\n",
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size"),
                made: Some("Box.http"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                key: None,
            },
            Declares {
                lang: "swift",
                src: "let LIMIT = 1\nvar total = 2\ntypealias Id = Int\nstruct Box { var size: Int }\n\
                      enum Color {\n  case Red\n  case Blue(Int), Green\n}\n\
                      protocol Shape {\n  associatedtype Unit\n  var width: Int { get }\n  func area() -> Int\n}\n",
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size"),
                made: None,
                member: Some("Color.Red Color.Blue Color.Green"),
                asked: Some("Shape.area Shape.width Shape.Unit"),
                key: None,
            },
            Declares {
                lang: "csharp",
                src: r#"class Box { const int LIMIT = 1; static int total = 2; int size; int Width { get; set; } void f(int plain) { int inner = 1, local = 2; } }
record Made(int http);
enum Color { Red, Blue = 2 }
delegate int Id(int inner);
interface Shape { int area(); }
"#,
                constant: Some("Box.LIMIT"),
                variable: Some("Box.total"),
                alias: Some("Id"),
                field: Some("Box.size Box.Width"),
                made: Some("Made.http"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "bash",
                src: r#"LIMIT=1
export total=2
alias local=ls
f() {
  local inner=1
}
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                ..NONE
            },
            Declares {
                lang: "bicep",
                src: r#"param LIMIT int
var total = LIMIT
type Id = string
type Box = {
  size: int
}
output all int = total
resource made 'a@1' = [for inner in all: { name: inner, local: 2 }]
"#,
                constant: Some("LIMIT"),
                variable: Some("total made"),
                alias: Some("Id"),
                field: Some("Box.size"),
                ..NONE
            },
            Declares {
                lang: "c",
                src: r#"const int LIMIT = 1;
int total = 2;
typedef int Id;
struct Box { int size; char *width; };
enum Color { Red, Blue = 2 };
int area(int inner);
void f(int plain) { int inner = 1, local = 2; }
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size Box.width"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("area"),
                ..NONE
            },
            Declares {
                lang: "cpp",
                src: r#"const int LIMIT = 1;
int total = 2;
using Id = int;
struct Box { int size = 1; };
enum class Color { Red, Blue = 2 };
class Shape { virtual int area() = 0; };
void f(int plain) { int inner = 1, local = 2; }
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "objc",
                src: r#"const int LIMIT = 1;
NSString *total = @"a";
typedef NSString Id;
@interface Box : NSObject
@property (nonatomic) int size;
@end
@protocol Shape
- (int)area;
@end
enum Color { Red, Blue };
void f(int plain) { int inner = 1, local = 2; }
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                alias: Some("Id"),
                field: Some("Box.size"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "zig",
                src: r#"const LIMIT = 1;
var total: u8 = 2;
const Id = u8;
const Box = struct { size: u8 };
const Color = enum { Red, Blue };
fn f(plain: u8) void { const inner = 1; var local = 2; _ = inner; }
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                field: Some("Box.size"),
                member: Some("Color.Red Color.Blue"),
                ..NONE
            },
            Declares {
                lang: "haskell",
                src: r#"limit = 1
type Id = Int
data Box = Box { size :: Int }
data Color = Red | Blue Int
class Shape a where
  area :: a -> Int
made = given { local = 1 }
f plain = inner where inner = let local = 2 in local
"#,
                alias: Some("Id"),
                field: Some("Box.size"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "julia",
                src: r#"const LIMIT = 1
total = 2
struct Box
    size::Int
    width
end
@enum Color Red Blue
function f(plain)
    inner = 1
    local local = 2
end
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                field: Some("Box.size Box.width"),
                ..NONE
            },
            Declares {
                lang: "perl",
                src: r#"use constant LIMIT => 1;
our $total = 2;
package Box;
has size => 1;
sub f { my $inner = 1; my ($local, @_) = (2); }
"#,
                constant: Some("LIMIT"),
                ..NONE
            },
            Declares {
                lang: "terraform",
                src: r#"variable "limit" {}
locals {
  total = { inner = 1 }
}
resource "aws_vpc" "main" { local = 1 }
output "id" { value = [for inner in var.limit : inner] }
"#,
                constant: Some("variable.limit"),
                variable: Some("locals.total aws_vpc.main"),
                ..NONE
            },
            Declares {
                lang: "groovy",
                src: r#"class Box { static final int LIMIT = 1; int size; def width = 2; void f(int plain) { def inner = 1; int local = 2 } }
enum Color { Red, Blue }
interface Shape { int area() }
println plain
"#,
                constant: Some("Box.LIMIT"),
                field: Some("Box.size Box.width"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "make",
                src: r#"LIMIT := 1
total ?= 2
define many
inner = 1
endef
all: local.o
	inner=1
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                ..NONE
            },
            Declares {
                lang: "ruby",
                src: r#"LIMIT = 1
class Box
  attr_accessor :size
  WIDTH = 2
  def f(plain)
    @http = plain
    inner = local = 1
  end
end
"#,
                constant: Some("LIMIT Box.WIDTH"),
                ..NONE
            },
            Declares {
                lang: "php",
                src: r#"<?php
const LIMIT = 1;
class Box { const WIDTH = 2; public int $size = 1; function __construct(private int $http) { $inner = $local = 1; } }
enum Color: int { case Red = 1; case Blue = 2; }
interface Shape { function area(); }
"#,
                constant: Some("LIMIT Box.WIDTH"),
                field: Some("Box.size"),
                made: Some("Box.http"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "scala",
                src: r#"object Main { val LIMIT = 1; var total = 2; type Id = Int }
case class Box(http: Int) { val size = 1; def f(plain: Int) = { val inner = 1; var local = 2; inner } }
enum Color { case Red, Blue }
trait Shape { def area: Int }
"#,
                constant: Some("Main.LIMIT"),
                variable: Some("Main.total"),
                alias: Some("Main.Id"),
                field: Some("Box.size"),
                made: Some("Box.http"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
            Declares {
                lang: "lua",
                src: r#"local LIMIT = 1
total = 2
local Box = { size = 1, deep = { width = 2 } }
Box.http = 3
function f(plain) local inner = { local1 = 1 } end
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                field: Some("Box.size"),
                key: Some("Box.deep Box.deep.width"),
                ..NONE
            },
            Declares {
                lang: "elixir",
                src: r#"defmodule Box do
  @limit 1
  @type id :: integer
  @callback area(integer) :: integer
  def f(plain) do
    inner = 1
    local = plain
  end
end
"#,
                constant: Some("Box.limit"),
                alias: Some("Box.id"),
                asked: Some("Box.area"),
                ..NONE
            },
            Declares {
                lang: "r",
                src: r#"LIMIT <- 1
total = 2
f <- function(plain) {
  inner <- 1
  local = 2
}
"#,
                constant: Some("LIMIT"),
                variable: Some("total"),
                ..NONE
            },
            Declares {
                lang: "proto",
                src: r#"syntax = "proto3";
message Box { int32 size = 1; oneof any { string width = 2; } }
enum Color { Red = 0; Blue = 1; }
service Shape { rpc area(Box) returns (Box); }
"#,
                field: Some("Box.size Box.any.width"),
                member: Some("Color.Red Color.Blue"),
                asked: Some("Shape.area"),
                ..NONE
            },
        ];
        // Kotlin's and Swift's packs declare what a function keeps for itself too, so their rows have no function
        // with one. Whichever language joins them has its own row here.
        let declaring: Vec<Lang> = Lang::all()
            .into_iter()
            .filter(|l| l.declares() && crate::intel::pack::is_by_hand(l.name()))
            .collect();
        for lang in &declaring {
            assert!(table.iter().any(|row| row.lang == lang.name()), "{} has no row", lang.name());
        }
        let mut wrong = Vec::new();
        for row in table {
            let symbols = parse(lang(row.lang), row.src).symbols;
            let all: Vec<(String, Kind)> =
                symbols.iter().enumerate().map(|(ix, s)| (qualified(&symbols, ix), s.kind)).collect();
            let value: &[Kind] = &[Kind::Constant, Kind::Field, Kind::Variable];
            for (names, kinds) in [
                (row.constant, value),
                (row.variable, value),
                (row.alias, &[Kind::Type] as &[Kind]),
                (row.field, value),
                (row.made, &[Kind::Field]),
                (row.member, &[Kind::Variant]),
                (row.asked, &[Kind::Function, Kind::Method, Kind::Field, Kind::Type]),
                (row.key, &[Kind::Field]),
            ] {
                for name in names.unwrap_or_default().split_whitespace() {
                    let found = all.iter().filter(|(q, k)| q == name && kinds.contains(k)).count();
                    if found != 1 {
                        wrong.push(format!("{}: {name} {found} times in {all:?}", row.lang));
                    }
                }
            }
            for name in ["_", "inner", "local"] {
                if symbols.iter().any(|s| s.name == name) {
                    wrong.push(format!("{}: {name} in {all:?}", row.lang));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_line_is_of_what_a_reader_would_say_it_is() {
        for (name, src, line, whose) in [
            (
                "typescript",
                "class A {\n  constructor(\n    private http: Http,\n  ) {\n    go();\n  }\n}\n",
                3,
                "A.http",
            ),
            ("javascript", "class A {\n  constructor() {\n    this.size = 1;\n  }\n}\n", 3, "A.constructor"),
            (
                "python",
                "class A:\n    size = 1\n    def __init__(self):\n        self.size = 1\n",
                4,
                "A.__init__",
            ),
            (
                "python",
                "class A:\n    size = 1\n    def __init__(self):\n        self.size = 1\n",
                2,
                "A.size",
            ),
            ("typescript", "const check = make({ max: 5 });\n", 1, "check"),
            (
                "typescript",
                "const all = {\n  one: { max: 5 },\n  two: {\n    max: 6,\n  },\n};\n",
                2,
                "all.one",
            ),
            (
                "typescript",
                "const all = {\n  one: { max: 5 },\n  two: {\n    max: 6,\n  },\n};\n",
                4,
                "all.two.max",
            ),
        ] {
            let src = "\n".repeat(40) + src;
            let symbols = parse(lang(name), &src).symbols;
            assert_eq!(
                at_line(&symbols, line + 40).map(|ix| qualified(&symbols, ix)).as_deref(),
                Some(whose),
                "{name}"
            );
        }
    }

    /// Clauses with the same name one after another are one function, and a spec or a doc before one hides none.
    #[test]
    fn an_elixir_function_is_declared_once_for_all_its_clauses() {
        let src = "defmodule Box do\n  @doc \"Puts it.\"\n  @spec put(atom, integer) :: atom\n  def put(:a, 1), do: :a\n  \
                   def put(b, n) do\n    {b, n}\n  end\n\n  @spec get(atom) :: atom\n  def get(a), do: a\n  \
                   def put(b), do: b\nend\n";
        let functions: Vec<_> =
            parse(lang("elixir"), src).symbols.into_iter().map(|s| (s.name, s.line)).collect();
        let functions: Vec<_> = functions.iter().map(|(name, line)| (name.as_str(), *line)).collect();
        assert_eq!(functions, [("Box", 1), ("put", 4), ("get", 10), ("put", 11)]);
    }

    #[test]
    fn a_name_beside_another_on_one_line_is_not_inside_it() {
        for (name, src) in [
            ("go", "package a\n\nconst (\n\tTwo, Three = 2, 3\n)\n\ntype T struct{ A, B int }\n"),
            ("typescript", "const Two = 2, Three = 3;\nclass T { A = 1; B = 2 }\n"),
        ] {
            let symbols = parse(lang(name), src).symbols;
            let mut all: Vec<String> = (0..symbols.len()).map(|ix| qualified(&symbols, ix)).collect();
            all.sort();
            assert_eq!(all, ["T", "T.A", "T.B", "Three", "Two"], "{name}");
        }
    }

    #[test]
    fn a_java_class_carries_its_methods_and_its_fields() {
        let src = concat!(
            "package com.acme;\n",                                  // 1
            "public class BookService implements Loader {\n",       // 2
            "  private final Clock clock;\n",                       // 3
            "  static final int MAX = 3;\n",                        // 4
            "  BookService(Clock clock) { this.clock = clock; }\n", // 5
            "  public void reload(int n) {\n",                      // 6
            "    this.clock.ids(n);\n",                             // 7
            "  }\n",                                                // 8
            "}\n",                                                  // 9
        );
        let found = named(lang("java"), src);
        assert!(found.contains(&("BookService".into(), "class", 2, 9)), "{found:?}");
        assert!(found.contains(&("BookService.clock".into(), "field", 3, 3)), "{found:?}");
        assert!(found.contains(&("BookService.MAX".into(), "field", 4, 4)), "{found:?}");
        assert!(found.contains(&("BookService.BookService".into(), "method", 5, 5)), "{found:?}");
        assert!(found.contains(&("BookService.reload".into(), "method", 6, 8)), "{found:?}");
        // A call is a mention on the line it is written on, whatever it resolves to, and the
        // shape says which of those it is without claiming what it resolves to.
        let parsed = parse(lang("java"), src);
        assert_eq!(at(&parsed, "ids"), vec![(7, Shape::Call)]);
        assert_eq!(at(&parsed, "Loader"), vec![(2, Shape::Type)]);
        assert_eq!(at(&parsed, "reload"), vec![(6, Shape::Declaration)]);
        assert_eq!(parsed.imports, vec!["package com.acme;"], "the lines that name a module");
    }

    /// The import statement is kept whole and its pieces are not: `{type Metrics, metrics}` on
    /// its own reads as a bare module `metrics`, which named another package's `metrics.ts`.
    #[test]
    fn an_import_is_kept_as_its_statement_not_its_pieces() {
        let src = "import {type Metrics, metrics as m} from '#/analytics/metrics'
import * as env from '#/env'
";
        let parsed = parse(lang("tsx"), src);
        assert_eq!(
            parsed.imports,
            vec![
                "import {type Metrics, metrics as m} from '#/analytics/metrics'",
                "import * as env from '#/env'"
            ]
        );
        let kotlin = parse(
            lang("kotlin"),
            "package a

import a.b.C
import a.b.D as E
",
        );
        assert!(kotlin.imports.iter().any(|l| l == "import a.b.D as E"), "{:?}", kotlin.imports);
        assert!(!kotlin.imports.iter().any(|l| l == "as E" || l == "E"), "{:?}", kotlin.imports);
    }

    /// CommonJS writes its imports as declarations and calls; the index keeps them as it keeps
    /// an `import`, and no other call or declaration.
    #[test]
    fn a_commonjs_require_is_kept_as_an_import() {
        let src = "const { total } = require('./total');
var api = require(\"./api\");
require('./setup');
const other = load('./x');
";
        let parsed = parse(lang("javascript"), src);
        assert_eq!(
            parsed.imports,
            vec![
                "const { total } = require('./total');",
                "var api = require(\"./api\");",
                "require('./setup');"
            ]
        );
    }

    #[test]
    fn an_angular_component_and_the_template_that_calls_it() {
        let ts = concat!(
            "@Component({ selector: 'app-books' })\n",     // 1
            "export class BooksComponent {\n",             // 2
            "  books: Book[] = [];\n",                     // 3
            "  reload(): void { this.service.load(); }\n", // 4
            "}\n",                                         // 5
            "export const ROUTES: Routes = [];\n",         // 6
            "export type Filter = 'all' | 'open';\n",      // 7
        );
        let found = named(lang("typescript"), ts);
        assert!(found.contains(&("BooksComponent".into(), "class", 2, 5)), "{found:?}");
        assert!(found.contains(&("BooksComponent.books".into(), "field", 3, 3)), "{found:?}");
        assert!(found.contains(&("BooksComponent.reload".into(), "method", 4, 4)), "{found:?}");
        assert!(found.contains(&("ROUTES".into(), "const", 6, 6)), "{found:?}");
        assert!(found.contains(&("Filter".into(), "type", 7, 7)), "{found:?}");
        // The template's call is inside one blob of HTML text, and is found anyway.
        let html = "<app-books>\n  <button (click)=\"reload()\">{{ books.length }}</button>\n";
        let parsed = parse(lang("html"), html);
        assert_eq!(at(&parsed, "reload"), vec![(2, Shape::Text)], "{:?}", parsed.mentions);
        assert_eq!(at(&parsed, "books"), vec![(2, Shape::Text)]);
        assert_eq!(at(&parsed, "app-books"), vec![(1, Shape::Other)]);
    }

    #[test]
    fn a_rust_method_is_named_for_the_impl_it_sits_in() {
        let src = concat!(
            "pub const MAX: usize = 3;\n",                       // 1
            "pub struct Git { root: PathBuf }\n",                // 2
            "impl Git {\n",                                      // 3
            "    pub fn show_file(&self) -> Result<String> {\n", // 4
            "        self.run(\"show\")\n",                      // 5
            "    }\n",                                           // 6
            "}\n",                                               // 7
            "fn free() {}\n",                                    // 8
        );
        let found = named(lang("rust"), src);
        assert!(found.contains(&("MAX".into(), "const", 1, 1)), "{found:?}");
        assert!(found.contains(&("Git.root".into(), "field", 2, 2)), "{found:?}");
        assert!(found.contains(&("Git.show_file".into(), "method", 4, 6)), "{found:?}");
        assert!(found.contains(&("free".into(), "fn", 8, 8)), "{found:?}");
    }

    #[test]
    fn a_call_whose_result_is_compared_is_not_the_same_as_a_call() {
        // When what changed is what a function returns, the use that compares its result
        // against something already stored is the one that breaks, and it reads like any
        // other call.
        let src = concat!(
            "const name = slugify(label);\n",                                      // 1
            "const found = inputs.find((i) => slugify(i.label) === fieldName);\n", // 2
            "if (slugify(a) !== stored) { drop(); }\n",                            // 3
        );
        let parsed = parse(lang("typescript"), src);
        assert_eq!(
            at(&parsed, "slugify"),
            vec![(1, Shape::Call), (2, Shape::Comparison), (3, Shape::Comparison)]
        );
    }

    #[test]
    fn a_function_called_inside_a_macro_is_called() {
        let parsed =
            parse(lang("rust"), "fn a() {\n  println!(\"{}\", fold::plan(1)?);\n  vec![plan, 1];\n}\n");
        assert_eq!(at(&parsed, "plan"), vec![(2, Shape::Call), (3, Shape::Other)]);
    }

    #[test]
    fn a_function_called_by_its_module_is_called() {
        let parsed = parse(lang("rust"), "fn a() {\n  fold::plan(1);\n  let f = fold::plan;\n}\n");
        assert_eq!(at(&parsed, "plan"), vec![(2, Shape::Call), (3, Shape::Field)]);
        assert_eq!(at(&parsed, "fold"), vec![(2, Shape::Field), (3, Shape::Field)]);
    }

    #[test]
    fn the_symbol_a_line_lands_in_is_the_innermost_one() {
        let src = "class A {\n  b() {\n    c();\n  }\n}\n";
        let parsed = parse(lang("typescript"), src);
        let ix = at_line(&parsed.symbols, 3).expect("line 3 is inside b()");
        assert_eq!(qualified(&parsed.symbols, ix), "A.b");
        assert_eq!(at_line(&parsed.symbols, 1).map(|i| qualified(&parsed.symbols, i)), Some("A".into()));
        assert_eq!(at_line(&parsed.symbols, 9), None);
    }

    #[test]
    fn a_language_without_a_query_declares_nothing_and_broken_code_no_more_than_it_says() {
        let parsed = parse(
            lang("scss"),
            ".book-row { color: red; }
",
        );
        assert!(parsed.symbols.is_empty());
        let parsed = parse(lang("rust"), "fn broken( {");
        assert!(parsed.symbols.iter().all(|s| s.name == "broken"), "{:?}", parsed.symbols);
    }
}
