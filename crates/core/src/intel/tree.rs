//! A file's syntax tree as a pack author reads it: every named node with the field it sits in,
//! its lines, and the text of its leaves — the vocabulary a framework or language query is
//! written in (`murdock intel tree PATH`). Guessing a grammar's node names is the slow part of
//! writing a query; this prints them.

use anyhow::{Result, anyhow};

use super::lang::Lang;

/// What to print: the lines a node must overlap to be shown (its parents always are), and
/// whether anonymous nodes — `(`, `class`, `=>` — are shown too.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub lines: Option<(u32, u32)>,
    pub anonymous: bool,
}

/// `text` parsed as `lang`, one node per line, indented by depth:
/// `  name: (identifier) 12:4 "OrderService"`.
pub fn render(lang: Lang, text: &str, options: Options) -> Result<String> {
    let language = lang.language().ok_or_else(|| anyhow!("{} does not load", lang.name()))?;
    let by = lang.pack().fingerprint();
    let tree = super::pack::with_parser(&language, |parser| super::pack::parse_within(parser, text, &by))
        .flatten()
        .ok_or_else(|| anyhow!("{} could not parse this file", lang.name()))?;
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut cursor = tree.walk();
    let mut depth = 0usize;
    loop {
        let node = cursor.node();
        let (start, end) = (node.start_position().row as u32 + 1, node.end_position().row as u32 + 1);
        let inside = options.lines.is_none_or(|(a, b)| start <= b && end >= a);
        let shown = inside && (node.is_named() || options.anonymous);
        if shown {
            let field = cursor.field_name().map(|f| format!("{f}: ")).unwrap_or_default();
            let kind =
                if node.is_named() { format!("({})", node.kind()) } else { format!("{:?}", node.kind()) };
            let col = node.start_position().column + 1;
            out.push_str(&format!("{}{field}{kind} {start}:{col}", "  ".repeat(depth)));
            if end != start {
                out.push_str(&format!("-{end}"));
            }
            // A leaf's text is what a predicate (`#eq?`, `#match?`) tests.
            if node.named_child_count() == 0 && node.is_named() {
                let t = node.utf8_text(bytes).unwrap_or("");
                let t: String = t.chars().take(60).collect();
                out.push_str(&format!(" {:?}", t.replace('\n', "⏎")));
            }
            if node.is_error() || node.is_missing() {
                out.push_str("  ← parse error");
            }
            out.push('\n');
        }
        // Down into a node that overlaps the lines; past one that does not.
        if inside && cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return Ok(out);
            }
            depth -= 1;
        }
    }
}

/// How many places in `tree` the parser could not read.
pub fn mistakes(tree: &tree_sitter::Tree) -> usize {
    let mut found = 0;
    walk(tree, |node| {
        let is_one = node.is_error() || node.is_missing();
        found += usize::from(is_one);
        !is_one && node.has_error()
    });
    found
}

/// Goes through `tree` from its start, and into each node that `goes_in` says so of. It calls itself nowhere: a file may
/// nest as deep as it likes, and a thread's stack is short.
pub(super) fn walk<'t>(tree: &'t tree_sitter::Tree, mut goes_in: impl FnMut(tree_sitter::Node<'t>) -> bool) {
    let mut cursor = tree.walk();
    loop {
        if goes_in(cursor.node()) && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}
