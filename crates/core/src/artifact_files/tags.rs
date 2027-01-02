//! A README as the Markdown it means: harmless HTML tags, links to a definition and indented code are put as plain
//! Markdown says them, before the text is read for drawing. A text with none of them comes out as it went in, and code
//! is never touched.

use super::scan::{Kind, Lines, attr, closing_ticks, list_item, scan};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

/// How deep tags are read inside each other. Past it they stay as written.
const MAX_NEST: usize = 16;
/// How far the end of a link's words is looked for.
const WORDS_MOST: usize = 1000;
/// How many lines a heading, a link or a summary may be long.
const LINES_MOST: usize = 40;

pub fn read(src: &str) -> Cow<'_, str> {
    if !["<", "]:", "    ", "\t"].iter().any(|sign| src.contains(sign)) {
        return Cow::Borrowed(src);
    }
    put(&without_comments(src)).into()
}

#[derive(Default)]
struct Out {
    text: String,
    /// A block began: the spaces before its words are the tags' layout.
    fresh: bool,
}

impl Out {
    fn here(&self) -> &str {
        &self.text[self.text.rfind('\n').map_or(0, |at| at + 1)..]
    }

    fn say(&mut self, words: &str) {
        for piece in words.split_inclusive('\n') {
            let laid_out = self.fresh && self.here().is_empty();
            let piece = if laid_out { piece.trim_start_matches([' ', '\t']) } else { piece };
            self.fresh &= piece.trim().is_empty();
            self.text.push_str(piece);
        }
    }

    /// What comes next is a paragraph of its own, or goes on in a line that cannot be parted.
    fn part(&mut self, flat: bool) {
        let here = self.here();
        if flat {
            if !here.is_empty() && !here.ends_with(' ') {
                self.say(" ");
            }
            return;
        }
        let words = here.trim();
        let marker = words.trim_start_matches(|c: char| c.is_ascii_digit());
        if words.is_empty() {
            let above = self.text.trim_end_matches([' ', '\t']);
            if !above.is_empty() && !above.ends_with("\n\n") {
                self.say("\n");
            }
        } else if !matches!(marker, "-" | "*" | "+" | "." | ")") {
            self.say("\n\n");
        }
        self.fresh = true;
    }
}

fn without_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let (mut walk, mut at, mut unclosed) = (Lines::default(), 0, false);
    while at < src.len() {
        // A comment that began on this line may have ended lines below.
        let (mut line, mut rest) = (String::new(), at..line_end(src, at));
        let kind = { walk }.of(&src[rest.clone()]);
        while !unclosed
            && kind == Kind::Words
            && let Some(open) = outside_code(&src[rest.clone()], "<!--").map(|n| rest.start + n)
        {
            let Some(close) = src[open + 4..].find("-->").map(|n| open + 4 + n + 3) else {
                unclosed = true;
                break;
            };
            line.push_str(&src[rest.start..open]);
            rest = close..line_end(src, close);
        }
        let whole = rest.start == at;
        line.push_str(&src[rest.clone()]);
        if !whole && line.trim().is_empty() {
            line = if line.ends_with('\n') { "\n".into() } else { String::new() };
        }
        walk.of(&line);
        out.push_str(&line);
        at = rest.end;
    }
    out
}

fn line_end(src: &str, at: usize) -> usize {
    src[at..].find('\n').map_or(src.len(), |n| at + n + 1)
}

fn outside_code(line: &str, what: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => i = past_code(b, i),
            _ if b[i..].starts_with(what.as_bytes()) => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// Past the code that the backticks at `i` open, or past them where nothing closes it.
fn past_code(b: &[u8], i: usize) -> usize {
    let n = b[i..].iter().take_while(|c| **c == b'`').count();
    closing_ticks(b, i + n, n).unwrap_or(i + n)
}

/// Where a definition goes, by its name in small letters.
type Defined<'a> = HashMap<String, &'a str>;

/// Where a text stands that is read.
#[derive(Clone, Copy)]
struct At<'a> {
    /// It cannot be parted into lines.
    flat: bool,
    /// In the words of a link, where a picture may stand and no other link.
    linked: bool,
    nest: usize,
    defined: &'a Defined<'a>,
}

fn put(src: &str) -> String {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut walk = Lines::default();
    let mut kinds: Vec<Kind> = lines.iter().map(|line| walk.of(line)).collect();
    // What stands in `<pre>` is code.
    let mut at = 0;
    while at < lines.len() {
        let opens = kinds[at] == Kind::Words && outside_code(lines[at], "<pre").is_some();
        let close = opens.then(|| lines[at..].iter().position(|l| l.contains("</pre>"))).flatten();
        if let Some(close) = close {
            kinds[at..=at + close].fill(Kind::Fence);
            at += close;
        }
        at += 1;
    }
    let mut defined = Defined::new();
    let mut defines = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        let first = at == 0 || kinds[at - 1] != Kind::Words || defines[at - 1];
        if kinds[at] == Kind::Words
            && first
            && let Some((name, address)) = definition(line)
        {
            defined.entry(name).or_insert(address);
            defines[at] = true;
        }
    }
    let mut out = Out::default();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        match kinds[at] {
            _ if defines[at] => {
                out.say(if line.ends_with('\n') { "\n" } else { "" });
                at += 1;
            }
            Kind::Indented => {
                let blank = |at: &usize| kinds[*at] == Kind::Blank;
                let runs = (at..lines.len()).take_while(|at| blank(at) || kinds[*at] == Kind::Indented);
                let last = runs.filter(|at| !blank(at)).last().unwrap_or(at);
                fenced(&lines[at..=last], &mut out);
                at = last + 1;
            }
            Kind::Words => {
                let flat = line.trim_start().starts_with(['>', '#', '|']);
                let to = run_end(&lines, &kinds, at);
                let to = if flat { to } else { whole_tags(&lines, &kinds, &defines, at, to) };
                let run = &src[offset(src, line)..offset(src, lines[to - 1]) + lines[to - 1].len()];
                inline(run, At { flat, linked: false, nest: 0, defined: &defined }, &mut out);
                out.fresh = false;
                at = to;
            }
            _ => {
                out.say(line);
                at += 1;
            }
        }
    }
    out.text
}

fn offset(src: &str, part: &str) -> usize {
    part.as_ptr() as usize - src.as_ptr() as usize
}

/// The lines that are one text with `at`: the page reads each such text for itself.
fn run_end(lines: &[&str], kinds: &[Kind], at: usize) -> usize {
    let quoted = |line: &str| line.trim_start().starts_with('>');
    let alone = |line: &str| {
        let line = line.trim();
        let rule = line.chars().all(|c| matches!(c, '-' | '*' | '_' | '=' | ' '));
        line.starts_with(['#', '|']) || rule
    };
    if alone(lines[at]) {
        return at + 1;
    }
    let goes_on = |line: &str| {
        let trimmed = line.trim();
        !alone(line) && !list_item(trimmed) && (!quoted(line) || quoted(lines[at]))
    };
    let more = (at + 1..lines.len()).take_while(|n| kinds[*n] == Kind::Words && goes_on(lines[*n]));
    more.last().map_or(at + 1, |last| last + 1)
}

/// Past `to`, where a heading, a link or a summary is open there: its end may stand under a blank line. One that
/// another of its name follows first has none.
fn whole_tags(lines: &[&str], kinds: &[Kind], defines: &[bool], at: usize, to: usize) -> usize {
    let (mut open, mut end) = (None, to);
    for (n, line) in lines.iter().enumerate().take(at + LINES_MOST).skip(at) {
        if n >= to && (open.is_none() || kinds[n] == Kind::Fence || defines[n]) {
            break;
        }
        let mut i = 0;
        while let Some(from) = outside_code(&line[i..], "<").map(|n| i + n) {
            let tag = tag(&line[from..]).filter(|tag| match tag.means {
                Means::Heading(_) | Means::Summary => true,
                Means::Link => tag.closes || attr(tag.whole, "href").is_some(),
                _ => false,
            });
            i = from + tag.as_ref().map_or(1, |tag| tag.whole.len());
            match (tag, open) {
                (Some(tag), None) if !tag.closes => open = Some(tag.name),
                (Some(tag), Some(name)) if tag.name.eq_ignore_ascii_case(name) => {
                    if !tag.closes {
                        return end;
                    }
                    (open, end) = (None, end.max(n + 1));
                }
                _ => {}
            }
        }
    }
    end
}

fn fenced(lines: &[&str], out: &mut Out) {
    let run = |line: &&str| line.trim_start().chars().take_while(|c| *c == '~').count();
    let delim = "~".repeat(lines.iter().map(run).max().unwrap_or(0).max(2) + 1);
    out.say(&format!("{delim}\n"));
    for line in lines {
        let line = line
            .strip_prefix('\t')
            .or_else(|| line.strip_prefix("    "))
            .unwrap_or(line.trim_start_matches(' '));
        out.say(line);
    }
    match out.here().is_empty() {
        true => out.say(&format!("{delim}\n")),
        false => out.say(&format!("\n{delim}")),
    }
}

/// `[name]: address "title"`, of an address that looks like one: a sentence may begin with a word in brackets.
fn definition(line: &str) -> Option<(String, &str)> {
    let rest = line.trim().strip_prefix('[')?;
    let (name, rest) = rest.split_once("]:")?;
    if name.trim().is_empty() || name.starts_with('^') || name.contains(['[', ']']) {
        return None;
    }
    let rest = rest.trim();
    let (address, title) = match rest.strip_prefix('<') {
        Some(rest) => rest.split_once('>')?,
        None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
    };
    let title = title.trim();
    let quoted = |a, b| title.len() > 1 && title.starts_with(a) && title.ends_with(b);
    let titled = title.is_empty() || quoted('"', '"') || quoted('\'', '\'') || quoted('(', ')');
    (titled && address.contains(['/', '.', '#', ':'])).then(|| (named(name), address))
}

fn named(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Means {
    /// Marks around the words, or none.
    Around(&'static str),
    Code,
    Link,
    /// The words before and after stand apart.
    Block,
    Heading(usize),
    Summary,
    Picture,
    Break,
    Nothing,
}

struct Tag<'a> {
    name: &'a str,
    means: Means,
    closes: bool,
    /// All of it, from its `<`.
    whole: &'a str,
}

fn means(name: &str) -> Option<Means> {
    Some(match name.to_ascii_lowercase().as_str() {
        "b" | "strong" => Means::Around("**"),
        "i" | "em" => Means::Around("*"),
        "sub" | "sup" | "span" => Means::Around(""),
        "code" | "kbd" => Means::Code,
        "a" => Means::Link,
        "p" | "div" | "center" | "details" => Means::Block,
        "summary" => Means::Summary,
        "img" => Means::Picture,
        "br" => Means::Break,
        "picture" | "source" => Means::Nothing,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Means::Heading(name[1..].parse().ok()?),
        _ => return None,
    })
}

/// The tag that `src` begins with, where it is a known one and written as one: `Vec<B>` is none.
fn tag(src: &str) -> Option<Tag<'_>> {
    let rest = src.strip_prefix('<')?;
    let closes = rest.starts_with('/');
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let name = &rest[..rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len())];
    let small = !name.contains(|c: char| c.is_ascii_uppercase());
    let large = name.len() > 1 && !name.contains(|c: char| c.is_ascii_lowercase());
    let means = means(name).filter(|_| small || large)?;
    let mut left = &rest[name.len()..];
    loop {
        let after = left.trim_start();
        let spaced = after.len() < left.len();
        if let Some(end) = after.strip_prefix("/>").or_else(|| after.strip_prefix('>')) {
            return Some(Tag { name, means, closes, whole: &src[..src.len() - end.len()] });
        }
        let key =
            after.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '<' | '"' | '\'' | '`'));
        let key = key.filter(|n| *n > 0 && spaced && !closes)?;
        left = &after[key..];
        let Some(value) = left.trim_start().strip_prefix('=') else { continue };
        let value = value.trim_start();
        let end = match value.chars().next()? {
            q @ ('"' | '\'') => value[1..].find(q)? + 2,
            _ => value.find(|c: char| c.is_whitespace() || matches!(c, '>' | '<' | '"' | '\'' | '`'))?,
        };
        left = &value[end..];
    }
}

/// Where the words of a tag end and what stands after its closing tag begins. One of its own name inside it has its own
/// end, where there is one for each.
fn closing(src: &str, from: usize, name: &str) -> Option<(usize, usize)> {
    let b = src.as_bytes();
    let (mut i, mut deep, mut last) = (from, 0, None);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => i = past_code(b, i),
            b'<' => {
                let Some(tag) = tag(&src[i..]).filter(|t| t.name.eq_ignore_ascii_case(name)) else {
                    i += 1;
                    continue;
                };
                let end = i + tag.whole.len();
                if tag.closes {
                    last = Some((i, end));
                    if deep == 0 {
                        break;
                    }
                    deep -= 1;
                } else {
                    deep += 1;
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    last
}

// recursion: one call a tag deep, `MAX_NEST` at most; cycle: artifact_files::tags::inline, artifact_files::tags::read_tag; deep test: tags_past_any_reason_read_as_text
fn inline(src: &str, at: At, out: &mut Out) {
    let b = src.as_bytes();
    // The names that nothing closes from here on: each is looked for once.
    let mut open: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let from = i;
        match b[i] {
            b'\\' => i += 1 + src[i + 1..].chars().next().map_or(0, char::len_utf8),
            b'`' => i = past_code(b, i),
            b'<' if at.nest < MAX_NEST => {
                if let Some(end) = read_tag(src, i, at, &mut open, out) {
                    i = end;
                    continue;
                }
                i += 1;
            }
            b'[' if !at.defined.is_empty() && (!at.linked || src[..i].ends_with('!')) => {
                if let Some((words, to, end)) = reference(src, i, at.defined) {
                    out.say("[");
                    inline(words, At { flat: true, linked: true, nest: at.nest + 1, ..at }, out);
                    out.say(&format!("]({})", super::scan::bare(to)));
                    i = end;
                    continue;
                }
                i += 1;
            }
            // One of the signs that said nothing here is passed as a letter.
            c => {
                let sign = usize::from(matches!(c, b'<' | b'['));
                i += src[i + sign..].find(['\\', '`', '<', '[']).map_or(b.len() - i, |n| n + sign);
            }
        }
        out.say(&src[from..i]);
    }
}

/// `[words][name]`, `[name][]` or `[name]`, of a name that is defined: its words, where it goes and its end.
fn reference<'a>(src: &'a str, at: usize, defined: &Defined<'a>) -> Option<(&'a str, &'a str, usize)> {
    let close = |open: usize| -> Option<usize> {
        let b = src.as_bytes();
        let (mut i, mut deep) = (open + 1, 1);
        while i < b.len().min(open + WORDS_MOST) {
            match b[i] {
                b'\\' => i += 1,
                b'`' => i = past_code(b, i) - 1,
                b'[' => deep += 1,
                b']' if deep == 1 => return Some(i),
                b']' => deep -= 1,
                _ => {}
            }
            i += 1;
        }
        None
    };
    let end = close(at)?;
    let words = &src[at + 1..end];
    let rest = &src[end + 1..];
    let goes = |name: &str| defined.get(&named(name)).copied();
    if rest.starts_with('(') {
        return None;
    }
    if rest.starts_with('[') {
        let to = close(end + 1)?;
        let name = &src[end + 2..to];
        return goes(if name.trim().is_empty() { words } else { name }).map(|to_| (words, to_, to + 1));
    }
    goes(words).map(|to| (words, to, end + 1))
}

fn read_tag<'a>(src: &'a str, from: usize, at: At, open: &mut Vec<&'a str>, out: &mut Out) -> Option<usize> {
    let tag = tag(&src[from..])?;
    let end = from + tag.whole.len();
    // `Foo<p>` is a type.
    let word = src[..from].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut words = || -> Option<(Range<usize>, usize)> {
        if tag.closes || open.contains(&tag.name) {
            return None;
        }
        let Some((to, past)) = closing(src, end, tag.name) else {
            open.push(tag.name);
            return None;
        };
        Some((end..to, past))
    };
    let read_as = |range: Range<usize>, flat: bool, linked: bool| {
        let mut inner = Out::default();
        inline(&src[range], At { flat, linked, nest: at.nest + 1, ..at }, &mut inner);
        inner.text
    };
    let read = |range: Range<usize>, flat: bool| read_as(range, flat, at.linked);
    // Whether what ends at `end` has its line to itself.
    let alone = |end: usize, out: &Out| {
        let rest = src[end..].split('\n').next().unwrap_or_default();
        !at.flat && out.here().trim().is_empty() && only_tags(rest)
    };
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    match tag.means {
        Means::Around(mark) => {
            let (range, past) = words()?;
            let inner = read(range, true);
            let bare = inner.trim();
            let (before, after) = (inner.len() - inner.trim_start().len(), inner.trim_end().len());
            match bare.is_empty() {
                true => out.say(&inner),
                false => out.say(&format!("{}{mark}{bare}{mark}{}", &inner[..before], &inner[after..])),
            }
            Some(past)
        }
        Means::Code => {
            let (range, past) = words()?;
            let written = one_line(&src[range]);
            let said = written
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&amp;", "&");
            if !said.is_empty() {
                let run = said.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let ticks = "`".repeat(run + 1);
                let room = if said.starts_with('`') || said.ends_with('`') { " " } else { "" };
                out.say(&format!("{ticks}{room}{said}{room}{ticks}"));
            }
            Some(past)
        }
        Means::Link => {
            let (range, past) = words()?;
            // A picture of the repository is worth more drawn than its words are as a link.
            let picture = alone(past, out).then(|| read_as(range.clone(), false, false));
            if let Some(picture) = picture.as_deref().map(str::trim).filter(|line| shows_own(line)) {
                out.say(picture);
                return Some(past);
            }
            let inner = one_line(&read_as(range, true, true));
            match attr(tag.whole, "href").map(|href| tag.whole[href].trim()).filter(|to| !to.is_empty()) {
                Some(to) if !inner.is_empty() => out.say(&format!("[{inner}]({})", super::scan::bare(to))),
                _ => out.say(&inner),
            }
            Some(past)
        }
        Means::Block | Means::Nothing if word && !tag.closes => None,
        Means::Nothing => Some(end),
        Means::Block => {
            out.part(at.flat);
            Some(end)
        }
        Means::Heading(_) | Means::Summary if tag.closes => {
            out.part(at.flat);
            Some(end)
        }
        Means::Heading(_) | Means::Summary if word => None,
        Means::Heading(level) => {
            let (range, past) = words()?;
            out.part(at.flat);
            let inner = read(range, false);
            let (pictures, said): (Vec<&str>, Vec<&str>) =
                inner.lines().map(str::trim).partition(|line| shows(line));
            for picture in pictures {
                out.say(picture);
                out.part(at.flat);
            }
            let said = one_line(&said.join(" "));
            if !said.is_empty() {
                out.say(&format!("{} {said}", "#".repeat(level)));
                out.part(at.flat);
            }
            Some(past)
        }
        Means::Summary => {
            let (range, past) = words()?;
            out.part(at.flat);
            let said = one_line(&read(range, true));
            match said.is_empty() || said.contains("**") {
                true => out.say(&said),
                false => out.say(&format!("**{said}**")),
            }
            out.part(at.flat);
            Some(past)
        }
        Means::Picture if tag.closes => None,
        Means::Picture => {
            let Some(from) =
                attr(tag.whole, "src").map(|r| tag.whole[r].trim()).filter(|from| !from.is_empty())
            else {
                return Some(end);
            };
            let alt = attr(tag.whole, "alt").map(|r| one_line(&tag.whole[r])).unwrap_or_default();
            // A link shows a picture's words, and one without any would be nothing to press.
            let alt = if at.linked && alt.is_empty() { "picture".to_string() } else { alt };
            let size = alone(end, out).then(|| size(tag.whole)).flatten().unwrap_or_default();
            out.say(&format!("![{}]({}){size}", alt.replace(['[', ']'], ""), super::scan::bare(from)));
            Some(end)
        }
        // Drawn as a line break already, and nothing where it has the line to itself.
        Means::Break => {
            let rest = src[end..].split('\n').next().unwrap_or_default();
            let nothing = out.here().trim().is_empty() || shows(out.here());
            (nothing && only_tags(rest) && !at.flat).then_some(end)
        }
    }
}

fn shows(line: &str) -> bool {
    matches!(scan(line).as_slice(), [s] if s.alone)
}

/// Whether the line is a picture that is a file of the repository.
fn shows_own(line: &str) -> bool {
    matches!(scan(line).as_slice(), [s] if s.alone && !s.target(line).contains("//"))
}

/// How large a picture is asked to be, as a sized Markdown picture says it. A height counts where no width does.
fn size(tag: &str) -> Option<String> {
    let said = |key: &str| {
        let value = tag[attr(tag, key)?].trim();
        let value = value.strip_suffix("px").unwrap_or(value);
        let number = value.strip_suffix('%').filter(|_| key == "width").unwrap_or(value);
        number.parse::<u32>().ok().filter(|n| *n > 0).map(|_| format!("{{{key}={value}}}"))
    };
    said("width").or_else(|| said("height"))
}

/// Whether nothing is said in `rest` but the tags that part blocks.
fn only_tags(mut rest: &str) -> bool {
    loop {
        rest = rest.trim_start();
        match tag(rest).filter(|t| matches!(t.means, Means::Block | Means::Nothing | Means::Break)) {
            Some(tag) => rest = &rest[tag.whole.len()..],
            None => return rest.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn said(src: &str) -> String {
        let text = read(src);
        let lines = text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
        let mut lines = lines.trim().to_string();
        while lines.contains("\n\n\n") {
            lines = lines.replace("\n\n\n", "\n\n");
        }
        lines
    }

    #[test]
    fn a_header_of_tags_is_the_markdown_it_means() {
        let src = "<p align=\"center\">\n  <img src=\"docs/logo.png\" width=\"120\" alt=\"Ledger\">\n</p>\n\
                   <h1 align=\"center\">led<i>ger</i></h1>\n<p>A <b>month</b>, closed.</p>\nMore.\n";
        assert_eq!(
            said(src),
            "![Ledger](docs/logo.png){width=120}\n\n# led*ger*\n\nA **month**, closed.\n\nMore."
        );
        assert_eq!(
            said("<h1>\n<img src=\"https://a.b/c.png\">\n Shop</h1>"),
            "![](https://a.b/c.png)\n\n# Shop"
        );
        assert_eq!(said("<a href=\"docs/a b.md\">\n  the docs\n</a>"), "[the docs](<docs/a b.md>)");
        assert_eq!(said("<a href=\"#x\"><img src=\"a.svg\" alt=\"ci\"></a> x"), "[![ci](a.svg)](#x) x");
    }

    #[test]
    fn a_linked_picture_of_the_repository_alone_on_its_line_is_drawn() {
        let linked = |img: &str| said(&format!("<p align='center'>\n<a href='https://a.b'>{img}</a>\n</p>"));
        assert_eq!(linked("<img src='logo.png' width='90'>"), "![](logo.png){width=90}");
        assert_eq!(linked("\n <img src='/logo.png' alt='Shop'>\n"), "![Shop](/logo.png)");
        assert_eq!(
            linked("<img src='https://a.b/ci.svg' alt='ci'>"),
            "[![ci](https://a.b/ci.svg)](https://a.b)"
        );
        assert_eq!(linked("<img src='https://a.b/ci.svg'>"), "[![picture](https://a.b/ci.svg)](https://a.b)");
        assert_eq!(linked("<img src='logo.png'> Shop"), "[![picture](logo.png) Shop](https://a.b)");
    }

    #[test]
    fn a_picture_by_name_stands_in_a_link_by_name() {
        let to = "\n\n[ci]: https://a.b/ci.svg\n[runs]: https://a.b/runs\n";
        let whole = "[![Build](https://a.b/ci.svg)](https://a.b/runs)";
        assert_eq!(said(&format!("[![Build][ci]][runs]{to}")), whole);
        assert_eq!(said(&format!("<a href='https://a.b/runs'>![Build][ci]</a>{to}")), whole);
        assert_eq!(said(&format!("[see [ci] here][runs]{to}")), "[see [ci] here](https://a.b/runs)");
    }

    #[test]
    fn a_picture_goes_the_way_a_markdown_picture_goes() {
        let picture = "<img width=\"40\" alt=\"an [x]\" src=\"https://a.b/c?x=1\" />";
        assert_eq!(
            said(&format!("<p align=\"center\">{picture}</p>")),
            "![an x](https://a.b/c?x=1){width=40}"
        );
        assert_eq!(said("Look <IMG SRC='a.png'> here, <img alt=\"none\">"), "Look ![](a.png) here,");
        assert_eq!(said("| <b>a</b> | <img src=\"b.png\"> |\n|--|--|"), "| **a** | ![](b.png) |\n|--|--|");
    }

    #[test]
    fn a_picture_alone_on_its_line_says_how_large_it_is() {
        let sized = |asks: &str| said(&format!("<p><img src='a.png' {asks}><br></p>"));
        assert_eq!(sized("width='50%' height=9"), "![](a.png){width=50%}");
        assert_eq!(sized("width=auto height='40px'"), "![](a.png){height=40}");
        assert_eq!(sized("height='40%' width=0"), "![](a.png)");
        assert_eq!(said("<img src='a.png' width=9> <img src='b.png' width=9>"), "![](a.png) ![](b.png)");
    }

    #[test]
    fn a_tag_goes_on_under_a_blank_line() {
        let title = "<h1 align=\"center\">\n  <img src=\"a.png\">\n\n    Shop\n</h1>\n\nMore.";
        assert_eq!(said(title), "![](a.png)\n\n# Shop\n\nMore.");
        assert_eq!(said("<a href=\"b.md\">\n\n![shot](a.png)\n\n</a>"), "![shot](a.png)");
        assert_eq!(said("<a name=\"x\">\n\nwords\n\n- item"), "<a name=\"x\">\n\nwords\n\n- item");
        let anchors = "<a name=\"x\">\n\n<a href=\"b.md\">\n\nwords\n\n";
        assert_eq!(said(&format!("{anchors}<a href=\"c.md\">c</a>")), format!("{anchors}[c](c.md)"));
        assert_eq!(said("<h2>a\n\n```\n</h2>\n```"), "<h2>a\n\n```\n</h2>\n```");
    }

    #[test]
    fn a_tag_in_one_of_its_own_name_has_its_own_end() {
        assert_eq!(said("<sub><sub>small print</sub></sub>"), "small print");
        assert_eq!(said("<span>a <span>b</span></span> c"), "a b c");
        assert_eq!(said("<b>a <b>b</b> c"), "**a <b>b** c", "one of the two has no end");
    }

    #[test]
    fn details_stand_open_under_their_summary() {
        let src = "<details>\n<summary>Why <code>a&lt;b&gt;</code></summary>\n\nBecause.\n\n</details>\n";
        assert_eq!(said(src), "**Why `a<b>`**\n\nBecause.");
        assert_eq!(said("H<sub>2</sub>O, press <kbd>Ctrl</kbd>"), "H2O, press `Ctrl`");
    }

    #[test]
    fn comments_vanish_with_all_that_is_in_them() {
        assert_eq!(said("a <!-- b --> c"), "a  c");
        assert_eq!(said("a\n<!--\n- [ ] b\n\n```\n-->\n- [ ] c"), "a\n\n- [ ] c");
        assert_eq!(said("a <!-- b"), "a <!-- b", "nothing closes it");
        assert_eq!(said("`<!--` b `-->`"), "`<!--` b `-->`");
    }

    #[test]
    fn a_link_by_name_goes_where_the_name_does() {
        let src = "See [the\nplans][Plans], [plans][] and [plans], ![x][p] and [y][z].\n\n\
                   [plans]: src/plans.rs \"Plans\"\n[p]: <a b.png>\n[WIP]: soon\n";
        let to = "(src/plans.rs)";
        assert_eq!(
            said(src),
            format!("See [the\nplans]{to}, [plans]{to} and [plans]{to}, ![x](<a b.png>) and [y][z].\n\n\n[WIP]: soon")
                .replace("\n\n\n", "\n\n")
        );
    }

    #[test]
    fn indented_code_is_code() {
        assert_eq!(said("So:\n\n    <b>a</b>\n\n      c\n\nend"), "So:\n\n~~~\n<b>a</b>\n\n  c\n~~~\n\nend");
        assert_eq!(said("- a\n\n    b"), "- a\n\n    b", "under an item it is the item's");
        assert_eq!(said("a\n    b"), "a\n    b", "a line that goes on");
    }

    #[test]
    fn what_is_no_known_tag_stays() {
        let src = "Vec<String>, Vec<B>, Map<i>, Foo<p>, a < b > c, <T>, <https://a.b>, <video src=\"a\">, \\<b>x</b>";
        assert_eq!(read(src), src);
        assert_eq!(read("<pre>\n<b>a</b>\n\n<i>b</i></pre>"), "<pre>\n<b>a</b>\n\n<i>b</i></pre>");
    }

    #[test]
    fn tags_past_any_reason_read_as_text() {
        let deep = "<b><i>".repeat(20_000) + "x" + &"</i></b>".repeat(20_000);
        crate::work::on_smallest_stack(|| {
            assert!(read(&deep).contains('x'));
            assert!(read(&"<b>".repeat(50_000)).starts_with("<b>"));
        });
    }

    fn words() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "words",
            " ",
            "\n",
            "\n\n",
            "- ",
            "> ",
            "# ",
            "Vec<String>",
            "<T>",
            "a < b",
            "`<video>`",
            "``",
            "`",
            "[a](b.md)",
            "[ ] ",
            "[x]",
            "**",
            "\\",
            "| a |",
            "```\n",
            "~~~\n",
            "<https://a.b>",
            "é",
            "\r\n",
            "---\n",
            "<video src=\"a\">",
            "Foo<p>",
            "  ",
        ])
    }

    proptest! {
        /// A text with no known tag, no definition and no indented code is itself, to the byte.
        #[test]
        fn a_text_without_them_comes_out_as_it_went_in(parts in prop::collection::vec(words(), 0..24)) {
            let src = parts.concat();
            prop_assume!(!src.contains("    "));
            prop_assert_eq!(&*read(&src), &src);
        }

        /// Tags, names and comments in code are its words.
        #[test]
        fn code_is_never_touched(parts in prop::collection::vec(prop::sample::select(vec![
            "words", "- item", "`<b>x</b>`", "a ``<!-- ` -->`` b", "```\n<p>\n\n    <i>a</i>\n</p>\n```",
            "~~~html\n<!--\n[a]: b.md\n~~~", "- a `<br>` and `[x][y]`", "> `<h1>a</h1>`", "| `<b>a</b>` |",
        ]), 0..12)) {
            let src = parts.join("\n\n");
            prop_assert_eq!(&*read(&src), &src);
        }

        /// What a page says is still said, whatever tags it stands in.
        #[test]
        fn no_word_is_lost(
            parts in prop::collection::vec(prop_oneof![words(), prop::sample::select(vec![
                "<p>", "</p>", "<b>", "</b>", "<h2>", "</h2>", "\n    code", "<br>", "<details>", "<code>", "</code>",
                "<summary>", "</summary>", "\n[x]: a.md\n", "<img src=\"https://a.b/c.png\">", "<a href=\"d\">", "</a>",
            ])], 0..30)
        ) {
            let src = parts.concat();
            prop_assert_eq!(read(&src).matches("words").count(), src.matches("words").count(), "{:?}", read(&src));
        }
    }
}
