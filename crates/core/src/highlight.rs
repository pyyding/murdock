use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::git::Git;
use crate::intel::pack::{Allowed, Busy};
use crate::intel::slow;
pub use crate::intel::{Lang, MAX_BYTES};
use crate::review::{FileDiff, FileStatus, LineKind};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

pub const FILE_LIMIT: usize = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Type,
    Function,
    Property,
    String,
    Number,
    Constant,
    Comment,
    Variable,
    Operator,
    Punctuation,
    Tag,
    Attribute,
}

const TOKENS: [Token; 13] = [
    Token::Keyword,
    Token::Type,
    Token::Function,
    Token::Property,
    Token::String,
    Token::Number,
    Token::Constant,
    Token::Comment,
    Token::Variable,
    Token::Operator,
    Token::Punctuation,
    Token::Tag,
    Token::Attribute,
];

const _: () = {
    let mut n = 0;
    while n < TOKENS.len() {
        assert!(TOKENS[n] as usize == n);
        n += 1;
    }
    assert!(Token::Attribute as usize + 1 == TOKENS.len());
};

const CAPTURES: &[(&str, Token)] = &[
    ("attribute", Token::Attribute),
    ("comment", Token::Comment),
    ("constant", Token::Constant),
    ("constructor", Token::Type),
    ("embedded", Token::Variable),
    ("escape", Token::String),
    ("function", Token::Function),
    ("keyword", Token::Keyword),
    ("label", Token::Keyword),
    ("number", Token::Number),
    ("operator", Token::Operator),
    ("property", Token::Property),
    ("punctuation", Token::Punctuation),
    ("string", Token::String),
    ("tag", Token::Tag),
    ("type", Token::Type),
    ("variable", Token::Variable),
    // Grammars write their queries for several editors, each with names of its own for the same thing.
    ("boolean", Token::Constant),
    ("character", Token::String),
    ("conditional", Token::Keyword),
    ("exception", Token::Keyword),
    ("field", Token::Property),
    ("float", Token::Number),
    ("include", Token::Keyword),
    ("method", Token::Function),
    ("module", Token::Type),
    ("namespace", Token::Type),
    ("parameter", Token::Variable),
    ("preproc", Token::Keyword),
    ("repeat", Token::Keyword),
    ("storageclass", Token::Keyword),
    ("special", Token::Constant),
    // Of two names of one length the first above wins, whichever is written first. These say the other.
    ("keyword.function", Token::Keyword),
    ("type.qualifier", Token::Keyword),
    ("variable.member", Token::Property),
    ("constant.character", Token::String),
    ("constant.numeric", Token::Number),
    ("markup.heading.marker", Token::Punctuation),
    ("markup.link.url", Token::String),
    ("markup.list", Token::Punctuation),
    ("markup.raw", Token::String),
];

impl Token {
    pub fn label(self) -> &'static str {
        match self {
            Token::Keyword => "keyword",
            Token::Type => "type",
            Token::Function => "function",
            Token::Property => "property",
            Token::String => "string",
            Token::Number => "number",
            Token::Constant => "constant",
            Token::Comment => "comment",
            Token::Variable => "variable",
            Token::Operator => "operator",
            Token::Punctuation => "punctuation",
            Token::Tag => "tag",
            Token::Attribute => "attribute",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FileSyntax {
    /// Of the lines the change takes away alone: every other line is drawn from the new side.
    pub old: Colours,
    pub new: Colours,
}

pub type Highlights = HashMap<usize, FileSyntax>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skipped {
    Binary,
    NoGrammar,
    TooBig(usize),
    PastLimit,
    Unreadable(String),
}

impl std::fmt::Display for Skipped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skipped::Binary => write!(f, "binary"),
            Skipped::NoGrammar => write!(f, "no grammar for this extension"),
            Skipped::TooBig(n) => write!(f, "{n} bytes, over the {MAX_BYTES} limit"),
            Skipped::PastLimit => write!(f, "past the {FILE_LIMIT}-file limit for one change"),
            Skipped::Unreadable(e) => write!(f, "unreadable: {e}"),
        }
    }
}

pub fn parse_file(git: &Git, rev: Option<&str>, file: &FileDiff) -> Result<FileSyntax, Skipped> {
    if file.binary {
        return Err(Skipped::Binary);
    }
    let lang = Lang::of_path_in(git.root(), &file.path).ok_or(Skipped::NoGrammar)?;
    let new_text = match file.status {
        FileStatus::Deleted => String::new(),
        _ => git.show_file(rev, &file.path).map_err(|e| Skipped::Unreadable(format!("{e:#}")))?,
    };
    if new_text.len() > MAX_BYTES {
        return Err(Skipped::TooBig(new_text.len()));
    }
    let started = std::time::Instant::now();
    let parsed = both_sides(lang, file, &new_text);
    tracing::debug!(target: "murdock::timing", ms = started.elapsed().as_millis(), "highlight {}", file.path);
    Ok(parsed)
}

/// Of the old side only the removed lines keep their colours: every other row is drawn from the new one.
fn both_sides(lang: Lang, file: &FileDiff, new_text: &str) -> FileSyntax {
    let old_text = file.old_side(&new_text.lines().collect::<Vec<_>>()).join("\n");
    let lines = file.hunks.iter().flat_map(|h| &h.lines);
    let gone = lines.filter(|l| l.kind == LineKind::Removed).filter_map(|l| l.old_no);
    let old = highlight(lang, &old_text).only(gone.map(|n| n as usize - 1));
    FileSyntax { old, new: highlight(lang, new_text) }
}

pub fn plan(root: Option<&std::path::Path>, files: &[FileDiff]) -> Vec<(usize, Result<Lang, Skipped>)> {
    let mut out = Vec::with_capacity(files.len());
    let mut taken = 0;
    for (ix, f) in files.iter().enumerate() {
        let planned = if f.binary {
            Err(Skipped::Binary)
        } else {
            let lang = match root {
                Some(root) => Lang::of_path_in(root, &f.path),
                None => Lang::of_path(&f.path),
            };
            match lang {
                None => Err(Skipped::NoGrammar),
                Some(lang) if taken < FILE_LIMIT => {
                    taken += 1;
                    Ok(lang)
                }
                Some(_) => Err(Skipped::PastLimit),
            }
        };
        out.push((ix, planned));
    }
    out
}

/// A coloured stretch of a line, in 8 bytes: a page of code has hundreds of thousands, and they stay for as long as the
/// page can be gone back to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Span {
    start: u32,
    /// How many bytes, over the token's own 8 bits.
    len_and_token: u32,
}

// A longer text is not coloured (`highlight`), so a stretch always fits.
const _: () = assert!(MAX_BYTES < 1 << 24);

impl Span {
    pub fn new(at: Range<usize>, token: Token) -> Self {
        debug_assert!(at.start <= at.end && at.len() < 1 << 24);
        Self { start: at.start as u32, len_and_token: (at.len() as u32) << 8 | token as u32 }
    }

    pub fn range(self) -> Range<usize> {
        let start = self.start as usize;
        start..start + (self.len_and_token >> 8) as usize
    }

    pub fn token(self) -> Token {
        TOKENS[(self.len_and_token & 0xff) as usize]
    }
}

impl std::fmt::Debug for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {:?}", self.range(), self.token())
    }
}

/// The colours of a text, line by line.
#[derive(Debug, Clone, Default)]
pub struct Colours {
    /// Of each line, its length and where its spans end.
    lines: Box<[(u32, u32)]>,
    spans: Box<[Span]>,
}

/// One line's: how long the line was when it was read, and its spans in order.
#[derive(Debug, Clone, Copy)]
pub struct LineColours<'a> {
    pub len: usize,
    pub spans: &'a [Span],
}

impl Colours {
    pub fn of(lines: impl IntoIterator<Item = (usize, Vec<Span>)>) -> Self {
        let (mut ends, mut spans) = (Vec::new(), Vec::new());
        for (len, mine) in lines {
            spans.extend(mine);
            ends.push((len as u32, spans.len() as u32));
        }
        Self { lines: ends.into(), spans: spans.into() }
    }

    pub fn get(&self, line: usize) -> Option<LineColours<'_>> {
        let &(len, end) = self.lines.get(line)?;
        let from = line.checked_sub(1).map_or(0, |before| self.lines[before].1);
        Some(LineColours { len: len as usize, spans: &self.spans[from as usize..end as usize] })
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = LineColours<'_>> {
        (0..self.lines.len()).map(|n| self.get(n).expect("one of its lines"))
    }

    /// The same with every line but those plain.
    fn only(&self, lines: impl Iterator<Item = usize>) -> Self {
        let kept: std::collections::HashSet<usize> = lines.collect();
        let mine = |(n, l): (usize, LineColours<'_>)| {
            (l.len, if kept.contains(&n) { l.spans.to_vec() } else { Vec::new() })
        };
        Self::of(self.iter().enumerate().map(mine))
    }

    /// What it holds, in bytes.
    pub fn weight(&self) -> usize {
        size_of_val(&*self.lines) + size_of_val(&*self.spans)
    }
}

pub(crate) fn capture_names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| CAPTURES.iter().map(|(n, _)| *n).collect())
}

pub fn highlight(lang: Lang, text: &str) -> Colours {
    let plain = || Lines::of(text).done();
    if text.len() > MAX_BYTES {
        return plain();
    }
    if let Some(words) = &lang.pack().words {
        let mut lines = Lines::of(text);
        words.colours(text).into_iter().for_each(|(range, token)| lines.push(range, token));
        return lines.done();
    }
    let Some(config) = lang.pack().highlight_config(capture_names()) else { return plain() };
    // With every other language, as each may be written inside of it.
    let by = || {
        let all: Vec<String> = Lang::all().into_iter().map(|lang| lang.pack().fingerprint()).collect();
        format!("{} colours, {}", lang.pack().fingerprint(), all.join(" "))
    };
    if slow::is_known(by, text) {
        return plain();
    }
    let mut lines = Lines::of(text);
    use crate::intel::pack::Pool;
    static HIGHLIGHTERS: Pool<Highlighter> = Pool::new();
    let mut highlighter = HIGHLIGHTERS.take().unwrap_or_else(|| {
        let mut h = Highlighter::new();
        crate::intel::pack::attach_store(&mut h.parser);
        h
    });
    {
        let busy = lang.pack().busy(lang.name(), crate::intel::pack::Timed::WithHost);
        crate::intel::pack::within_budget(|allowed| {
            colour(&mut highlighter, &config, lang, text, (&busy, allowed), &mut lines);
            if allowed.is_spent() {
                slow::remember(&by(), text);
            }
        });
    }
    HIGHLIGHTERS.put(highlighter);
    lines.done()
}

/// The lines of a text while it is coloured.
struct Lines {
    /// Where each begins, and how long it is.
    at: Vec<(usize, usize)>,
    /// Each span with the line it is in.
    spans: Vec<(u32, Span)>,
}

impl Lines {
    fn of(text: &str) -> Self {
        let mut start = 0;
        let place = |line: &str| {
            let at = (start, line.len());
            start += line.len() + 1;
            at
        };
        Self { at: text.split('\n').map(place).collect(), spans: Vec::new() }
    }

    fn push(&mut self, range: Range<usize>, token: Token) {
        let first = self.at.partition_point(|&(start, _)| start <= range.start).saturating_sub(1);
        for (n, &(start, len)) in self.at.iter().enumerate().skip(first) {
            if start >= range.end {
                break;
            }
            let from = range.start.saturating_sub(start).min(len);
            let to = (range.end - start).min(len);
            if from < to {
                self.spans.push((n as u32, Span::new(from..to, token)));
            }
        }
    }

    fn done(mut self) -> Colours {
        // They come in the text's order, so this moves nothing: the lines' ends are only right if they do.
        self.spans.sort_by_key(|(line, _)| *line);
        let mut end = 0;
        let lines = self.at.iter().enumerate().map(|(n, (_, len))| {
            end += self.spans[end..].iter().take_while(|(line, _)| *line as usize == n).count();
            (*len as u32, end as u32)
        });
        Colours { lines: lines.collect(), spans: self.spans.iter().map(|(_, span)| *span).collect() }
    }
}

fn colour(
    highlighter: &mut Highlighter,
    config: &HighlightConfiguration,
    lang: Lang,
    text: &str,
    (busy, allowed): (&Busy, &Allowed),
    lines: &mut Lines,
) {
    let past_budget = || {
        tracing::warn!(
            target: "murdock::ui",
            ms = crate::intel::pack::budget().as_millis(),
            "{} highlight abandoned past its budget, left plain",
            lang.name()
        );
    };
    let injected = Injected::default();
    let configs = |name: &str| busy.loads(|| injected.config(Lang::injected(name)?, allowed));
    let events = match highlighter.highlight(config, text.as_bytes(), None, Some(&allowed.flag), configs) {
        Ok(events) => events,
        Err(tree_sitter_highlight::Error::Cancelled) => return past_budget(),
        Err(e) => {
            tracing::debug!(target: "murdock::ui", "highlight failed: {e}");
            return;
        }
    };
    let mut open: Vec<Token> = Vec::new();
    for event in events {
        match event {
            Ok(HighlightEvent::HighlightStart(h)) => open.push(CAPTURES[h.0].1),
            Ok(HighlightEvent::HighlightEnd) => {
                open.pop();
            }
            Ok(HighlightEvent::Source { start, end }) => {
                let Some(&token) = open.last() else { continue };
                lines.push(start..end, token);
            }
            Err(tree_sitter_highlight::Error::Cancelled) => {
                lines.spans.clear();
                return past_budget();
            }
            Err(e) => {
                tracing::debug!(target: "murdock::ui", "highlight stopped: {e}");
                break;
            }
        }
    }
}

// recursion: a chain one link per language injected, let go of by a loop (`Drop`); deep test:
// a_long_chain_of_injected_languages_is_let_go_of_by_a_loop
#[derive(Default)]
struct Injected {
    config: OnceCell<(Lang, Option<Arc<HighlightConfiguration>>)>,
    next: OnceCell<Box<Injected>>,
}

impl Drop for Injected {
    fn drop(&mut self) {
        let mut next = self.next.take();
        while let Some(mut link) = next {
            next = link.next.take();
        }
    }
}

impl Injected {
    fn config(&self, lang: Lang, allowed: &Allowed) -> Option<&HighlightConfiguration> {
        let mut held = self;
        loop {
            let load = || allowed.loads(|| lang.pack().highlight_config(capture_names()));
            let (of, config) = held.config.get_or_init(|| (lang, load()));
            if *of == lang {
                return config.as_deref();
            }
            held = held.next.get_or_init(Box::default);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_chain_of_injected_languages_is_let_go_of_by_a_loop() {
        let mut chain = Injected::default();
        for _ in 0..100_000 {
            let link = Injected::default();
            let _ = link.next.set(Box::new(chain));
            chain = link;
        }
        crate::work::on_smallest_stack(move || drop::<Injected>(chain));
    }

    fn lang(name: &str) -> Lang {
        Lang::named(name).expect("a pack of that name")
    }

    fn tokens_of(lang: Lang, text: &str) -> Vec<Vec<(&str, Token)>> {
        highlight(lang, text)
            .iter()
            .zip(text.split('\n'))
            .map(|(h, line)| h.spans.iter().map(|s| (&line[s.range()], s.token())).collect())
            .collect()
    }

    #[test]
    fn a_capture_takes_the_role_its_name_begins_with_and_stays_plain_where_none_does() {
        let rust = tokens_of(lang("rust"), "fn f() -> u8 { println!(\"{}\", true) }");
        let roles = [
            ("u8", Token::Type),
            ("{", Token::Punctuation),
            ("println", Token::Function),
            ("true", Token::Constant),
        ];
        for (text, role) in roles {
            assert!(rust[0].contains(&(text, role)), "{text}: {:?}", rust[0]);
        }
        let md = tokens_of(lang("markdown"), "# Title\n\n[a](http://x)");
        assert_eq!(md, [vec![("#", Token::Punctuation)], vec![], vec![]], "a title and a link take no role");
    }

    #[test]
    fn a_highlight_past_its_budget_is_left_plain() {
        let text = "fn f() { let x = 1; }\n".repeat(2_000);
        let plain =
            crate::intel::pack::with_budget(std::time::Duration::ZERO, || highlight(lang("rust"), &text));
        assert_eq!(plain.iter().len(), text.split('\n').count());
        assert!(plain.iter().all(|l| l.spans.is_empty()));
        assert!(highlight(lang("rust"), &text).iter().any(|l| !l.spans.is_empty()));
    }

    /// A page's first look at a language in it took the time of the page, which stayed plain.
    #[test]
    fn a_language_that_loads_takes_no_time_from_the_page_it_is_in() {
        use crate::intel::pack::{Times, sweep, with_times, within_budget};
        use std::time::Duration;
        let js = lang("javascript");
        // It stays while another test reads with it.
        while js.pack().language().is_some() && sweep(&[js.pack()], Duration::ZERO) == 0 {
            std::thread::yield_now();
        }
        // It takes some 60 ms to load.
        with_times(Times { budget: Duration::from_millis(5), hung: Duration::from_secs(3600) }, || {
            within_budget(|allowed| {
                assert!(Injected::default().config(js, allowed).is_some());
                assert_eq!(allowed.flag.load(std::sync::atomic::Ordering::Relaxed), 0);
            })
        });
    }

    #[test]
    fn a_language_inside_another_is_coloured_by_its_own_pack() {
        let md = "# T\n\n```rust\nfn main() { let x = 1; }\n```\n\n```js\nconst a = \"s\";\n```\n";
        let lines = tokens_of(lang("markdown"), md);
        assert!(lines[3].contains(&("fn", Token::Keyword)), "rust fence: {:?}", lines[3]);
        assert!(lines[7].contains(&("const", Token::Keyword)), "js fence by its alias: {:?}", lines[7]);

        let html =
            "<div>\n<script>\nconst x = 1;\n</script>\n<style>\n.a { color: red; }\n</style>\n</div>\n";
        let lines = tokens_of(lang("html"), html);
        assert!(lines[2].contains(&("const", Token::Keyword)), "script: {:?}", lines[2]);
        assert!(!lines[5].is_empty(), "style is coloured: {:?}", lines[5]);
    }

    #[test]
    fn csharp_and_project_files_keep_indentation_and_get_colours() {
        assert_eq!(Lang::of_path("Plugin.cs"), Some(lang("csharp")));
        assert_eq!(Lang::of_path("Plugin.csproj"), Some(lang("xml")));
        let source = "public sealed class Plugin {\n    public string Name => \"Metadata Cleanup\";\n}";
        let tokens = tokens_of(lang("csharp"), source);
        assert!(tokens[0].contains(&("public", Token::Keyword)), "{:?}", tokens[0]);
        assert!(tokens[0].contains(&("Plugin", Token::Type)), "{:?}", tokens[0]);
        assert!(tokens[1].iter().any(|(_, t)| *t == Token::String), "{:?}", tokens[1]);
        let colours = highlight(lang("csharp"), source);
        assert_eq!(colours.get(1).unwrap().spans[0].range().start, 4, "leading spaces are untouched");
        let xml =
            tokens_of(lang("xml"), "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup />\n</Project>");
        assert!(xml[0].iter().any(|(_, t)| *t == Token::Tag), "{:?}", xml[0]);
        assert!(xml[0].iter().any(|(_, t)| *t == Token::String), "{:?}", xml[0]);
    }

    #[test]
    fn typescript_reads_as_an_editor_reads_it() {
        let src = "// note\nexport class A implements B {\n  private items: Map<string, C> = new Map();\n}";
        let lines = tokens_of(lang("typescript"), src);
        assert_eq!(lines[0], vec![("// note", Token::Comment)]);
        assert!(lines[1].contains(&("export", Token::Keyword)), "{:?}", lines[1]);
        assert!(lines[1].contains(&("A", Token::Type)), "{:?}", lines[1]);
        assert!(lines[2].contains(&("items", Token::Property)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("string", Token::Type)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("=", Token::Operator)), "{:?}", lines[2]);
    }

    #[test]
    fn a_decorator_and_an_attribute_are_coloured_to_their_last_character() {
        let ts = tokens_of(lang("typescript"), "@Injectable({ providedIn: 'root' })");
        assert!(ts[0].contains(&("@", Token::Punctuation)), "{:?}", ts[0]);
        assert!(ts[0].contains(&(":", Token::Punctuation)), "{:?}", ts[0]);
        let html = tokens_of(lang("html"), "<app-menu class=\"row\" [x]='y'>");
        assert!(html[0].contains(&("=", Token::Punctuation)), "{:?}", html[0]);
        assert!(html[0].contains(&("\"", Token::Punctuation)), "{:?}", html[0]);
        assert!(html[0].contains(&("'", Token::Punctuation)), "{:?}", html[0]);
        assert!(html[0].contains(&("row", Token::String)), "the value is still a string");
    }

    #[test]
    fn java_is_coloured_between_its_words_as_well_as_on_them() {
        let src = concat!(
            "import com.acme.time.Clock;\n",
            "@Service\n",
            "public class Api {\n",
            "  private final Clock clock;\n",
            "  static final int MAX = 3;\n",
            "  List<String> names(int n) { return this.clock.ids(n); }\n",
            "}",
        );
        let lines = tokens_of(lang("java"), src);
        assert!(lines[0].contains(&("Clock", Token::Type)), "{:?}", lines[0]);
        assert!(lines[1].contains(&("Service", Token::Attribute)), "{:?}", lines[1]);
        assert!(lines[2].contains(&("public", Token::Keyword)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("Api", Token::Type)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("{", Token::Punctuation)), "{:?}", lines[2]);
        assert!(lines[3].contains(&("clock", Token::Property)), "{:?}", lines[3]);
        assert!(lines[5].contains(&("clock", Token::Property)), "{:?}", lines[5]);
        assert!(lines[4].contains(&("MAX", Token::Constant)), "{:?}", lines[4]);
        assert!(lines[4].contains(&("=", Token::Operator)), "{:?}", lines[4]);
        assert!(lines[5].contains(&("names", Token::Function)), "{:?}", lines[5]);
        assert!(lines[5].contains(&("int", Token::Type)), "{:?}", lines[5]);
        assert!(lines[5].contains(&(".", Token::Punctuation)), "{:?}", lines[5]);
        assert!(lines[5].contains(&("<", Token::Punctuation)), "{:?}", lines[5]);
    }

    #[test]
    fn rust_and_a_comment_that_spans_lines() {
        let lines = tokens_of(lang("rust"), "/* one\n   two */\nfn f() -> u8 { 1 }");
        assert_eq!(lines[0], vec![("/* one", Token::Comment)]);
        assert_eq!(lines[1], vec![("   two */", Token::Comment)]);
        assert!(lines[2].contains(&("fn", Token::Keyword)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("f", Token::Function)), "{:?}", lines[2]);
    }

    #[test]
    fn scss_names_more_than_the_bundled_query_does() {
        let lines = tokens_of(lang("scss"), ".row {\n  flex-direction: column;\n  width: 100%;\n}");
        assert!(lines[0].contains(&("row", Token::Type)), "{:?}", lines[0]);
        assert!(lines[1].contains(&("flex-direction", Token::Property)), "{:?}", lines[1]);
        assert!(lines[2].contains(&("100", Token::Number)), "{:?}", lines[2]);
    }

    #[test]
    fn the_old_side_keeps_the_colours_of_its_removed_lines_alone() {
        let diff = crate::review::parse(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n fn a() {}\n-fn b() {}\n\
             +fn c() {}\n fn d() {}\n",
            crate::review::Scope::Staged,
        );
        let both = both_sides(lang("rust"), &diff.files[0], "fn a() {}\nfn c() {}\nfn d() {}\n");
        let coloured = |c: &Colours| c.iter().map(|l| !l.spans.is_empty()).collect::<Vec<_>>();
        assert_eq!(coloured(&both.old), [false, true, false]);
        assert_eq!(coloured(&both.new), [true, true, true, false]);
        assert_eq!(both.old.get(1).unwrap().spans[0], Span::new(0..2, Token::Keyword));
    }

    #[test]
    fn the_parse_plan_skips_what_it_cannot_highlight() {
        let diff = crate::review::parse(
            "diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -1 +1 @@\n-x\n+y\n\
             diff --git a/b.png b/b.png\nBinary files a/b.png and b/b.png differ\n\
             diff --git a/c.txt b/c.txt\n--- a/c.txt\n+++ b/c.txt\n@@ -1 +1 @@\n-x\n+y\n\
             diff --git a/d.scss b/d.scss\n--- a/d.scss\n+++ b/d.scss\n@@ -1 +1 @@\n-x\n+y\n",
            crate::review::Scope::Staged,
        );
        let planned = plan(None, &diff.files);
        assert_eq!(planned[0].1, Ok(lang("typescript")));
        assert_eq!(planned[1].1, Err(Skipped::Binary));
        assert_eq!(planned[2].1, Err(Skipped::NoGrammar), "a .txt has no grammar");
        assert_eq!(planned[3].1, Ok(lang("scss")));
    }

    #[test]
    fn every_line_comes_back_even_without_a_grammar_or_within_a_huge_file() {
        assert!(Lang::of_path("src/app/thing.component.ts").is_some());
        assert!(Lang::of_path("Cargo.lock").is_some());
        assert_eq!(Lang::of_path("image.png"), None);
        let huge = "x\n".repeat(MAX_BYTES);
        assert_eq!(highlight(lang("rust"), &huge).iter().len(), huge.split('\n').count());
        assert!(highlight(lang("rust"), &huge).iter().all(|l| l.spans.is_empty()));
    }

    #[test]
    fn every_language_colours_its_fixture_as_it_did_before() {
        use crate::intel::parity;
        for name in parity::fixture_names() {
            let lang = Lang::of_path(&name).unwrap_or_else(|| panic!("{name} maps to no language"));
            let text = crate::trace::read_to_string(parity::fixtures().join(&name)).expect("fixture");
            let mut got = String::new();
            for (ix, (h, line)) in highlight(lang, &text).iter().zip(text.split('\n')).enumerate() {
                for (r, t) in h.spans.iter().map(|s| (s.range(), s.token())) {
                    got.push_str(&format!(
                        "{}:{}-{} {} {:?}\n",
                        ix + 1,
                        r.start,
                        r.end,
                        t.label(),
                        &line[r.clone()]
                    ));
                }
            }
            assert!(!got.is_empty(), "{name} came back in one colour");
            parity::golden(&format!("{name}.highlight"), &got);
        }
    }

    #[test]
    fn an_angular_template_colours_its_bindings_interpolations_and_blocks() {
        let src = crate::trace::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/lang/books.component.html"),
        )
        .unwrap();
        let angular = Lang::of_path("src/app/books.component.html").expect("a language");
        assert_eq!(angular.name(), "angular");
        assert_eq!(Lang::of_path("index.html").map(|l| l.name()), Some("html"));
        let lines = tokens_of(angular, &src);
        assert!(lines[2].contains(&("click", Token::Keyword)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("reload", Token::Function)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("busy", Token::Variable)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("{{", Token::Punctuation)), "{:?}", lines[2]);
        assert!(lines[2].contains(&("length", Token::Property)), "{:?}", lines[2]);
        assert!(lines[3].contains(&("if", Token::Keyword)), "{:?}", lines[3]);
        assert!(lines[3].contains(&("@", Token::Punctuation)), "{:?}", lines[3]);
        assert!(lines[5].contains(&("for", Token::Keyword)), "{:?}", lines[5]);
        assert!(lines[5].contains(&("track", Token::Keyword)), "{:?}", lines[5]);
        assert!(lines[6].contains(&("uppercase", Token::Function)), "{:?}", lines[6]);
        assert!(lines[7].contains(&("empty", Token::Keyword)), "{:?}", lines[7]);
        assert!(lines[11].contains(&("else", Token::Keyword)), "{:?}", lines[11]);
        assert!(lines[14].contains(&("switch", Token::Keyword)), "{:?}", lines[14]);
        assert!(lines[18].contains(&("defer", Token::Keyword)), "{:?}", lines[18]);
        assert!(lines[1].contains(&("app-books", Token::Tag)), "{:?}", lines[1]);
        assert!(lines[0].iter().all(|(_, t)| *t == Token::Comment), "{:?}", lines[0]);
    }
}
