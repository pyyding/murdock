//! A language that has no parser, read by a few rules that a person or their agent wrote (`intel::taught`): how it writes
//! comments and strings, its own words, and the lines that declare a name.
//!
//! Comments and strings are found first, in one pass. The patterns then see each line without them, so none has to
//! know of them, and one line at a time, so none can hold a file up: the engine takes time in the length of the
//! line, a pattern has a size it may not pass, and a file has the budget of any other (`pack::budget`).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail, ensure};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use super::pack::Deadline;
use super::slow;
use super::symbols::{KINDS, Kind, Mentions, Parsed, Shape, Symbol, kind_of, push};
use crate::highlight::Token;

/// The most patterns a language may have, and how big one may get.
const MOST_PATTERNS: usize = 64;
const BIGGEST_PATTERN: usize = 1 << 20;
/// A longer line is no code anybody wrote.
pub const LONGEST: usize = 2000;
/// Each work is slow by itself: what is quick in the same file is still done.
const PATTERNS: &str = "patterns";

/// `words.toml` of a pack: `[words]` and `[[declares]]` of a `language.toml`, whose text says what each is
/// (`taught::EXAMPLE`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Rules {
    pub line_comments: Vec<String>,
    /// Those that are one only where nothing stands before them on their line.
    pub first_comments: Vec<String>,
    /// Signs that begin like a comment and open none: `#!` where `#` is one.
    pub not_comments: Vec<String>,
    pub block_comments: Vec<[String; 2]>,
    pub nested_comments: bool,
    pub strings: Vec<Quoted>,
    pub in_names: String,
    pub keywords: Vec<String>,
    pub types: Vec<String>,
    pub constants: Vec<String>,
    pub any_case: bool,
    pub capitals_are_types: bool,
    pub imports: Vec<String>,
    /// The variables and parameters of a function. None at all is something else than none said: then no name is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locals: Option<Vec<String>>,
    pub declares: Vec<Declares>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quoted {
    pub open: String,
    /// The same as `open`, where it is not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escape: Option<String>,
    /// It may go on over the end of a line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lines: bool,
}

impl Quoted {
    fn close(&self) -> &str {
        self.close.as_deref().unwrap_or(&self.open)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declares {
    pub kind: String,
    pub line: String,
    /// The kinds of declaration that it has to stand in one of, where there are any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<String>,
}

/// The rules of one language, its patterns made ready on first use.
#[derive(Debug)]
pub struct Words {
    pub rules: Rules,
    ready: OnceLock<Result<Ready, String>>,
    /// The hash of the rules.
    key: OnceLock<String>,
}

#[derive(Debug)]
struct Ready {
    /// What opens a comment or a string, the longest first.
    opens: Vec<(String, Opens)>,
    own: HashMap<String, Token>,
    imports: Vec<Regex>,
    locals: Vec<Regex>,
    declares: Vec<(Kind, Vec<Kind>, Regex)>,
}

#[derive(Debug, Clone, Copy)]
enum Opens {
    Nothing,
    Line,
    First,
    Block(usize),
    Quoted(usize),
}

/// One pattern, in a sentence that says what to write instead where it cannot be used.
pub fn pattern(text: &str, names_one: bool, any_case: bool) -> Result<Regex> {
    let made = RegexBuilder::new(text)
        .case_insensitive(any_case)
        .size_limit(BIGGEST_PATTERN)
        .dfa_size_limit(BIGGEST_PATTERN)
        .build();
    let made = made.map_err(|e| match e {
        regex::Error::CompiledTooBig(_) => {
            anyhow::anyhow!("the pattern is too big: write a shorter one, without counts such as {{1,500}}")
        }
        // The first lines draw the pattern again with a mark under the place.
        e => anyhow::anyhow!(
            "{}",
            e.to_string().lines().last().unwrap_or_default().trim_start_matches("error: ")
        ),
    })?;
    ensure!(
        !names_one || made.capture_names().flatten().any(|n| n == "name"),
        "the pattern does not say which part is the name: write (?<name>…) around it"
    );
    Ok(made)
}

pub fn kind(name: &str) -> Result<Kind> {
    kind_of(name).with_context(|| {
        let known: Vec<&str> = KINDS.iter().map(|(name, _)| *name).collect();
        format!("`{name}` is no kind this app knows: write one of {}", known.join(", "))
    })
}

/// How a file writes `kind`.
pub fn called(kind: Kind) -> &'static str {
    KINDS.iter().find(|(_, k)| *k == kind).map_or(kind.label(), |(name, _)| name)
}

impl Words {
    pub fn new(rules: Rules) -> Words {
        Words { rules, ready: OnceLock::new(), key: OnceLock::new() }
    }

    /// `f`, unless `what`, a work of these rules, took too long for `text`, now or before.
    fn within<T>(&self, what: &str, text: &str, f: impl FnOnce(&Ready, &mut Deadline) -> T) -> Option<T> {
        let ready = self.ready().ok()?;
        let key =
            self.key.get_or_init(|| crate::text::sha256(toml::to_string(&self.rules).unwrap_or_default()));
        let by = || format!("{key} {what}");
        if slow::is_known(by, text) {
            return None;
        }
        let mut deadline = Deadline::start();
        let out = f(ready, &mut deadline);
        (!deadline.ran_out(&by(), text)).then_some(out)
    }

    pub fn declares(&self) -> bool {
        !self.rules.declares.is_empty()
    }

    /// Why its rules cannot be used.
    pub fn check(&self) -> Result<()> {
        self.ready().map(drop).map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn ready(&self) -> Result<&Ready, &String> {
        self.ready.get_or_init(|| Ready::of(&self.rules).map_err(|e| format!("{e:#}"))).as_ref()
    }

    /// The bytes of the whole name that `pressed`, a range of `line`, is in: `paid?` where `paid` was pressed, and
    /// `total` where `$total` was and the sign is no part of a name.
    pub fn name_at(&self, line: &str, pressed: Range<usize>) -> Option<Range<usize>> {
        let is_part = |c: char| c.is_alphanumeric() || c == '_' || self.rules.in_names.contains(c);
        let said = line.get(pressed.clone())?;
        let start = pressed.start + (said.len() - said.trim_start_matches(|c| !is_part(c)).len());
        let from = line[..start].trim_end_matches(is_part).len();
        let to = line.len() - line[pressed.end..].trim_start_matches(is_part).len();
        (from < to && from <= pressed.end).then_some(from..to)
    }

    /// What a function names for itself is known, so whatever else is declared is what a name means.
    pub fn knows_locals(&self) -> bool {
        self.rules.locals.is_some()
    }

    /// The line and the byte column of the variable or parameter that `name` is at `place`: the last one before it, in the
    /// function around it. None where a declaration of the file stands there.
    pub fn local(&self, text: &str, name: &str, place: (u32, u32)) -> Option<(u32, u32)> {
        let any = self.rules.locals.as_ref().is_some_and(|locals| !locals.is_empty());
        any.then(|| {
            self.within("a variable", text, |ready, deadline| {
                self.local_by(ready, deadline, text, name, place)
            })
        })??
    }

    fn local_by(
        &self,
        ready: &Ready,
        deadline: &mut Deadline,
        text: &str,
        name: &str,
        place: (u32, u32),
    ) -> Option<(u32, u32)> {
        let read = ready.read(&self.rules, text, deadline);
        let symbols: Vec<Symbol> = ready.declared(&read, text, deadline).into_iter().map(|d| d.1).collect();
        let is_function = |s: &&Symbol| matches!(s.kind, Kind::Function | Kind::Method | Kind::Macro);
        let around = symbols.iter().filter(is_function).filter(|s| s.start <= place.0 && place.0 <= s.end);
        let (from, to) = around.max_by_key(|s| s.start).map_or((1, u32::MAX), |s| (s.start, s.end));
        let names: HashMap<usize, usize> = read.names.iter().map(|r| (r.start, r.end)).collect();
        let is_it =
            |said: &str| if self.rules.any_case { said.eq_ignore_ascii_case(name) } else { said == name };
        let mut best = None;
        let mut start = 0;
        for (said, line) in read.bare.split('\n').zip(1u32..) {
            if deadline.check().is_break() {
                return None;
            }
            if (from..=to).contains(&line) && said.len() <= LONGEST {
                let caught = ready
                    .locals
                    .iter()
                    .flat_map(|p| p.captures_iter(ended(said)))
                    .filter_map(|c| c.name("name"));
                let all = caught.filter(|m| {
                    is_it(m.as_str()) && names.get(&(start + m.start())) == Some(&(start + m.end()))
                });
                let places = all.map(|m| (line, m.start() as u32));
                best = places.filter(|at| *at <= place).chain(best).max();
            }
            start += said.len() + 1;
        }
        let (line, _) = best?;
        let is_declared = |s: &Symbol| s.line == line && is_it(&s.name) && !is_function(&s);
        (!symbols.iter().any(is_declared)).then_some(best).flatten()
    }

    /// Of each pattern of `locals`, how many names it finds in `text`.
    pub fn locals_in(&self, text: &str) -> Vec<usize> {
        let found = self.within("variables", text, |ready, deadline| {
            let read = ready.read(&self.rules, text, deadline);
            let lines: Vec<&str> =
                read.bare.split('\n').map(ended).filter(|line| line.len() <= LONGEST).collect();
            let count = |p: &Regex| lines.iter().map(|line| p.captures_iter(line).count()).sum();
            ready.locals.iter().map(count).collect()
        });
        found.unwrap_or_default()
    }

    /// The word is the language's own and no name.
    pub fn is_its_own(&self, word: &str) -> bool {
        self.ready().is_ok_and(|ready| ready.own(&self.rules, word).is_some())
    }

    /// The colours of `text`, in its order. Empty where it took too long.
    pub fn colours(&self, text: &str) -> Vec<(Range<usize>, Token)> {
        self.within("colours", text, |ready, deadline| ready.read(&self.rules, text, deadline).spans)
            .unwrap_or_default()
    }

    pub fn parse(&self, text: &str) -> Parsed {
        let parsed = self.within(PATTERNS, text, |ready, deadline| {
            let read = ready.read(&self.rules, text, deadline);
            ready.parsed(&read, text, deadline)
        });
        parsed.unwrap_or_else(|| Parsed { abandoned: self.ready().is_ok(), ..Parsed::default() })
    }

    /// Of each `[[declares]]`, what it finds in `text`: the line and the name.
    pub fn found_by(&self, text: &str) -> Vec<Vec<(u32, String)>> {
        let found = self.within(PATTERNS, text, |ready, deadline| {
            let read = ready.read(&self.rules, text, deadline);
            let mut out = vec![Vec::new(); ready.declares.len()];
            for (by, sym) in ready.declared(&read, text, deadline) {
                out[by].push((sym.line, sym.name));
            }
            out
        });
        found.unwrap_or_default()
    }

    /// The lines of `text` that bring something in, each as it is written.
    pub fn import_lines<'t>(&self, text: &'t str) -> Vec<(u32, &'t str)> {
        let lines = self.within("imports", text, |ready, deadline| {
            let read = ready.read(&self.rules, text, deadline);
            ready.imports(&read, deadline)
        });
        let lines = lines.unwrap_or_default();
        let said: Vec<&str> = text.split('\n').collect();
        lines.into_iter().filter_map(|line| Some((line, said.get(line as usize - 1)?.trim()))).collect()
    }
}

/// A text once its comments and strings are known.
struct Read {
    spans: Vec<(Range<usize>, Token)>,
    /// The text, as long as it was, with a space for each byte of a comment or in a string.
    bare: String,
    /// The words that may be names.
    names: Vec<Range<usize>>,
}

struct Found {
    by: usize,
    line: u32,
    name: Range<usize>,
}

impl Ready {
    fn of(rules: &Rules) -> Result<Ready> {
        let locals = rules.locals.as_deref().unwrap_or_default();
        let many = rules.imports.len() + rules.declares.len() + locals.len();
        ensure!(many <= MOST_PATTERNS, "{many} patterns, and {MOST_PATTERNS} is the most");
        let mut opens = Vec::new();
        opens.extend(rules.not_comments.iter().map(|open| (open.clone(), Opens::Nothing)));
        opens.extend(rules.line_comments.iter().map(|open| (open.clone(), Opens::Line)));
        opens.extend(rules.first_comments.iter().map(|open| (open.clone(), Opens::First)));
        opens.extend(
            rules.block_comments.iter().enumerate().map(|(n, [open, _])| (open.clone(), Opens::Block(n))),
        );
        opens.extend(rules.strings.iter().enumerate().map(|(n, q)| (q.open.clone(), Opens::Quoted(n))));
        let closes = rules.block_comments.iter().map(|[_, close]| close.as_str());
        let closes = closes.chain(rules.strings.iter().map(Quoted::close));
        if opens.iter().map(|(open, _)| open.as_str()).chain(closes).any(str::is_empty) {
            bail!("a comment or a string that opens or closes with nothing: write its sign");
        }
        opens.sort_by_key(|(open, _)| std::cmp::Reverse(open.len()));
        let mut own = HashMap::new();
        for (all, token) in [
            (&rules.types, Token::Type),
            (&rules.constants, Token::Constant),
            (&rules.keywords, Token::Keyword),
        ] {
            let as_read = |word: &String| if rules.any_case { word.to_lowercase() } else { word.clone() };
            own.extend(all.iter().map(|word| (as_read(word), token)));
        }
        let any_case = rules.any_case;
        let imports = rules.imports.iter().map(|p| pattern(p, false, any_case)).collect::<Result<_>>()?;
        let locals = locals.iter().map(|p| pattern(p, true, any_case)).collect::<Result<_>>()?;
        let declares = rules.declares.iter().map(|d| {
            let inside = d.inside.iter().map(|one| kind(one)).collect::<Result<_>>()?;
            Ok((kind(&d.kind)?, inside, pattern(&d.line, true, any_case)?))
        });
        Ok(Ready { opens, own, imports, locals, declares: declares.collect::<Result<_>>()? })
    }

    fn own(&self, rules: &Rules, word: &str) -> Option<Token> {
        match rules.any_case {
            true => self.own.get(&word.to_lowercase()).copied(),
            false => self.own.get(word).copied(),
        }
    }

    fn read(&self, rules: &Rules, text: &str, deadline: &mut Deadline) -> Read {
        let mut read = Read { spans: Vec::new(), bare: String::new(), names: Vec::new() };
        let mut bare = text.as_bytes().to_vec();
        let mut blank = |range: Range<usize>| {
            bare[range].iter_mut().filter(|b| !matches!(**b, b'\n' | b'\r')).for_each(|b| *b = b' ');
        };
        let is_in_name = |c: char| c.is_alphanumeric() || c == '_' || rules.in_names.contains(c);
        let is_first = |at: usize| {
            let before = text[..at].trim_end_matches([' ', '\t', '\u{feff}']);
            before.is_empty() || before.ends_with('\n')
        };
        let opens = |at: usize| {
            let begins = |open: &str| begins(&text[at..], open, rules.any_case, is_in_name);
            self.opens
                .iter()
                .find(|(open, how)| begins(open) && (!matches!(how, Opens::First) || is_first(at)))
        };
        // Of each kind of string, up to where none is closed any more: looked for once.
        let mut unclosed = vec![0; rules.strings.len()];
        let mut at = 0;
        let mut steps = 0u32;
        while let Some(c) = text[at..].chars().next() {
            steps = steps.wrapping_add(1);
            if steps.is_multiple_of(4096) && deadline.check().is_break() {
                break;
            }
            let line_end = |at: usize| text[at..].find('\n').map_or(text.len(), |n| at + n);
            match opens(at) {
                Some((open, Opens::Nothing)) => {
                    at += open.len();
                    continue;
                }
                Some((_, Opens::Line | Opens::First)) => {
                    let end = line_end(at);
                    read.spans.push((at..end, Token::Comment));
                    blank(at..end);
                    at = end;
                    continue;
                }
                Some((open, Opens::Block(n))) => {
                    let close = &rules.block_comments[*n][1];
                    let end = block_end(text, at + open.len(), open, close, rules.nested_comments);
                    read.spans.push((at..end, Token::Comment));
                    blank(at..end);
                    at = end;
                    continue;
                }
                Some((open, Opens::Quoted(n))) if at >= unclosed[*n] => {
                    let quoted = &rules.strings[*n];
                    let from = at + open.len();
                    let limit = if quoted.lines { text.len() } else { line_end(at) };
                    match string_end(&text[from..limit], quoted) {
                        Some(inside) => {
                            let end = from + inside + quoted.close().len();
                            read.spans.push((at..end, Token::String));
                            blank(from..from + inside);
                            at = end;
                            continue;
                        }
                        // One sign of it alone is none: `'a` in Rust, an apostrophe.
                        None => unclosed[*n] = limit,
                    }
                }
                _ => {}
            }
            if !is_in_name(c) {
                at += c.len_utf8();
                continue;
            }
            let mut end = at + c.len_utf8();
            while let Some(c) = text[end..].chars().next().filter(|c| is_in_name(*c)) {
                // `name--` and what follows is a comment, though a name may hold a dash.
                if !(c.is_alphanumeric() || c == '_') && opens(end).is_some() {
                    break;
                }
                end += c.len_utf8();
            }
            let word = &text[at..end];
            let is_called = text[end..].starts_with('(');
            let token = match self.own(rules, word) {
                Some(token) => {
                    // A project may declare what the language's own list has too: `Color`.
                    if token != Token::Keyword {
                        read.names.push(at..end);
                    }
                    Some(token)
                }
                None if c.is_ascii_digit() => Some(Token::Number),
                None if !word.chars().any(|c| c.is_alphanumeric() || c == '_') => None,
                None => {
                    read.names.push(at..end);
                    let is_capital = rules.capitals_are_types && c.is_uppercase();
                    is_capital.then_some(Token::Type).or(is_called.then_some(Token::Function))
                }
            };
            read.spans.extend(token.map(|token| (at..end, token)));
            at = end;
        }
        // Spaces for whole characters: it is UTF-8 as it was.
        read.bare = String::from_utf8(bare).unwrap_or_default();
        read
    }

    /// What the patterns find, in the order of the lines and of the places in one, and of the patterns for one name.
    fn found(&self, read: &Read, deadline: &mut Deadline) -> Vec<Found> {
        let mut out = Vec::new();
        let is_name: HashMap<usize, usize> = read.names.iter().map(|r| (r.start, r.end)).collect();
        let (mut start, mut line) = (0, 0);
        for whole in read.bare.split('\n') {
            let text = ended(whole);
            line += 1;
            let first = out.len();
            for (by, (.., pattern)) in self.declares.iter().enumerate() {
                if text.len() > LONGEST || text.trim().is_empty() {
                    break;
                }
                if deadline.check().is_break() {
                    return out;
                }
                for caught in pattern.captures_iter(text).filter_map(|c| c.name("name")) {
                    let name = start + caught.start()..start + caught.end();
                    // A keyword is no name.
                    if is_name.get(&name.start).is_some_and(|end| *end >= name.end) && !name.is_empty() {
                        out.push(Found { by, line, name });
                    }
                }
            }
            out[first..].sort_by_key(|f| (f.name.start, f.by));
            start += whole.len() + 1;
        }
        out
    }

    /// What is declared, and by which pattern.
    fn declared(&self, read: &Read, text: &str, deadline: &mut Deadline) -> Vec<(usize, Symbol)> {
        let lines = Lines::of(&read.bare);
        let mut out: Vec<(usize, Symbol)> = Vec::new();
        // The declarations around the one at hand, outermost first.
        let mut around: Vec<usize> = Vec::new();
        let mut last = None;
        for Found { by, line, name } in self.found(read, deadline) {
            if deadline.check().is_break() {
                break;
            }
            // The first pattern that finds a name says what it is.
            if last == Some(name.start) {
                continue;
            }
            let (kind, inside, _) = &self.declares[by];
            let kind = *kind;
            around.retain(|ix| out[*ix].1.end >= line);
            // `Two, Three = 2, 3`: neither is in the other. `enum Side { Left, Right }`: both are in it. And a member that
            // stands further in than the one before it is in what that one is in.
            let is_beside = |sym: &Symbol| {
                sym.line == line && !sym.kind.has_bases()
                    || sym.kind == kind && matches!(kind, Kind::Variant | Kind::Field | Kind::Constant)
            };
            let depth = around.iter().rposition(|ix| !is_beside(&out[*ix].1)).map_or(0, |at| at + 1);
            let parent = depth.checked_sub(1).map(|at| around[at]);
            let holder = parent.map(|ix| out[ix].1.kind);
            if !inside.is_empty() && !holder.is_some_and(|holder| inside.contains(&holder)) {
                continue;
            }
            // What a function names for itself is no declaration of the file.
            if kind == Kind::Constant && matches!(holder, Some(Kind::Function | Kind::Method)) {
                continue;
            }
            last = Some(name.start);
            around.truncate(depth);
            around.push(out.len());
            let kind = match holder {
                Some(around) if kind == Kind::Function && around.has_bases() => Kind::Method,
                _ => kind,
            };
            let is_on_its_line = parent.is_some_and(|ix| out[ix].1.line == line);
            let sym = Symbol {
                name: text[name].to_string(),
                kind,
                start: line,
                end: if is_on_its_line { line } else { lines.end_of(line) },
                line,
                parent,
                bases: None,
                body: None,
            };
            out.push((by, sym));
        }
        out
    }

    fn imports(&self, read: &Read, deadline: &mut Deadline) -> Vec<u32> {
        let mut out = Vec::new();
        for (text, line) in read.bare.split('\n').map(ended).zip(1u32..) {
            if deadline.check().is_break() {
                break;
            }
            if text.len() <= LONGEST && self.imports.iter().any(|p| p.is_match(text)) {
                out.push(line);
            }
        }
        out
    }

    fn parsed(&self, read: &Read, text: &str, deadline: &mut Deadline) -> Parsed {
        let lines = Lines::of(&read.bare);
        let symbols: Vec<Symbol> = self.declared(read, text, deadline).into_iter().map(|d| d.1).collect();
        let import_lines = self.imports(read, deadline);
        let imports = lines.said(text, &import_lines);
        let import_lines: HashSet<u32> = import_lines.into_iter().collect();
        let declared: HashSet<(u32, &str)> = symbols.iter().map(|s| (s.line, s.name.as_str())).collect();
        let mut mentions: Mentions = HashMap::new();
        for range in &read.names {
            let (name, line) = (&text[range.clone()], lines.line_of(range.start));
            let before = read.bare[..range.start].trim_end_matches(' ');
            let shape = if declared.contains(&(line, name)) {
                Shape::Declaration
            } else if import_lines.contains(&line) {
                Shape::Import
            } else if read.bare[range.end..].starts_with('(') {
                Shape::Call
            } else if before.ends_with('.') || before.ends_with("->") || before.ends_with("::") {
                Shape::Field
            } else {
                Shape::Other
            };
            push(&mut mentions, name, line, shape);
        }
        Parsed { symbols, mentions, imports, abandoned: false }
    }
}

/// Whether `text` begins with the sign `open`. One that is a word, as `REM`, is all of the word.
fn begins(text: &str, open: &str, any_case: bool, is_in_name: impl Fn(char) -> bool) -> bool {
    let is_word = open.chars().all(char::is_alphanumeric);
    let same = match text.get(..open.len()) {
        Some(said) if is_word && any_case => said.eq_ignore_ascii_case(open),
        Some(said) => said == open,
        None => false,
    };
    same && !(is_word && text[open.len()..].starts_with(is_in_name))
}

/// Where a block comment that opened before `from` ends, its closing sign included.
fn block_end(text: &str, from: usize, open: &str, close: &str, is_nested: bool) -> usize {
    let (mut at, mut depth) = (from, 1);
    while let Some(n) = text[at..].find(close) {
        if is_nested {
            depth += text[at..at + n].matches(open).count();
        }
        depth -= 1;
        at += n + close.len();
        if depth == 0 {
            return at;
        }
    }
    text.len()
}

/// Where in `text` a string is closed.
fn string_end(text: &str, quoted: &Quoted) -> Option<usize> {
    let close = quoted.close();
    let Some(escape) = quoted.escape.as_deref().filter(|e| !e.is_empty()) else { return text.find(close) };
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        // A sign that is doubled to be one of the string, as `''`: the one that closes has no other behind it.
        if rest.starts_with(escape) && (escape != close || rest[escape.len()..].starts_with(close)) {
            at += escape.len();
            at += text[at..].chars().next().map_or(0, char::len_utf8);
        } else if rest.starts_with(close) {
            return Some(at);
        } else {
            at += c.len_utf8();
        }
    }
    None
}

/// The lines of a text without its comments: where each starts, how far in what it says does, and for one that leaves a
/// bracket open, the line that closes the first of them.
struct Lines<'t> {
    starts: Vec<usize>,
    said: Vec<&'t str>,
    closed: Vec<Option<usize>>,
}

/// A line as a pattern sees it, whose `$` is before the end that Windows writes.
fn ended(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

fn indent(said: &str) -> usize {
    said.len() - said.trim_start().len()
}

impl<'t> Lines<'t> {
    fn of(bare: &'t str) -> Lines<'t> {
        let mut at = 0;
        let mut starts = Vec::new();
        let said: Vec<&str> = bare
            .split('\n')
            .map(|line| {
                starts.push(at);
                at += line.len() + 1;
                line.trim_end()
            })
            .collect();
        let mut closed: Vec<Option<usize>> = vec![None; said.len()];
        let (mut open, mut of_each): (Vec<(usize, usize)>, [usize; 3]) = (Vec::new(), [0; 3]);
        for (n, line) in said.iter().enumerate() {
            for c in line.bytes() {
                if let Some(kind) = b"{([".iter().position(|b| *b == c) {
                    open.push((kind, n));
                    of_each[kind] += 1;
                } else if let Some(kind) =
                    b"})]".iter().position(|b| *b == c).filter(|kind| of_each[*kind] > 0)
                {
                    // One that nothing closed in between is no bracket here.
                    while let Some((other, from)) = open.pop() {
                        of_each[other] -= 1;
                        if other == kind {
                            closed[from] = Some(n).filter(|n| *n > from);
                            break;
                        }
                    }
                }
            }
        }
        Lines { starts, said, closed }
    }

    fn line_of(&self, at: usize) -> u32 {
        self.starts.partition_point(|start| *start <= at) as u32
    }

    fn said(&self, text: &str, lines: &[u32]) -> Vec<String> {
        let all: Vec<&str> = text.split('\n').collect();
        lines
            .iter()
            .filter_map(|n| all.get(*n as usize - 1))
            .map(|line| super::imports::kept(line.trim()))
            .collect()
    }

    /// The last line of what is declared on `line`: where its brackets close, or else all that stands further in, and
    /// a word that closes it.
    fn end_of(&self, line: u32) -> u32 {
        let at = line as usize - 1;
        let next = |at: usize| (at + 1..self.said.len()).find(|n| !self.said[*n].is_empty());
        let begins = |n: usize| self.said[n].trim_start().starts_with('{');
        // `fn total(`, then `) -> u32`, then `{`: each goes on from where the one before it closed.
        let opened = |at: usize| {
            let below = next(at).filter(|n| begins(*n) && !self.said[at].ends_with([';', '}']));
            self.closed[at].or_else(|| below.map(|n| self.closed[n].unwrap_or(n)))
        };
        let mut end = at;
        while let Some(to) = opened(end) {
            end = to;
        }
        if end > at {
            return end as u32 + 1;
        }
        let own = indent(self.said[at]);
        for (n, said) in self.said.iter().copied().enumerate().skip(at + 1) {
            if said.is_empty() {
                continue;
            }
            if indent(said) > own {
                end = n;
                continue;
            }
            // `end`, in the languages that write a word for it.
            let is_a_word = said.trim_start().chars().all(char::is_alphanumeric);
            return if is_a_word && indent(said) == own && end > at { n as u32 + 1 } else { end as u32 + 1 };
        }
        end as u32 + 1
    }
}
