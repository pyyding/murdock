//! The pictures and recordings a markdown text shows, found once for every caller: where each
//! one is, its address and whether it stands on a line of its own. Code is passed over: fenced
//! and indented blocks and inline spans show nothing.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// `![alt](address "title")`, with Bitbucket's `{: …}` after it or not.
    Markdown,
    /// `<img … src="address" …>`.
    Img,
    /// `<video … src="address" …>`, up to its `</video>` on the same line.
    Video,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub syntax: Syntax,
    /// All of it, `{: …}` included.
    pub whole: Range<usize>,
    /// The address as written: inside the `<…>` when it is bracketed.
    pub href: Range<usize>,
    /// The words between `![` and `]`; empty for a tag.
    pub alt: Range<usize>,
    /// Nothing else on its line but spaces.
    pub alone: bool,
}

impl Shown {
    pub fn target<'a>(&self, text: &'a str) -> &'a str {
        &text[self.href.clone()]
    }

    pub fn alt<'a>(&self, text: &'a str) -> &'a str {
        &text[self.alt.clone()]
    }
}

/// Every picture and recording `text` shows, in reading order.
pub fn scan(text: &str) -> Vec<Shown> {
    let mut lines = Hosted::default();
    scan_as(text, |line| lines.of(line))
}

/// The same, where code is what the page draws as code.
pub fn scan_drawn(text: &str) -> Vec<Shown> {
    let mut lines = Lines::default();
    scan_as(text, |line| lines.of(line))
}

fn scan_as(text: &str, mut kind: impl FnMut(&str) -> Kind) -> Vec<Shown> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        if matches!(kind(line), Kind::Fence | Kind::Indented) {
            continue;
        }
        let body = line.trim_end_matches(['\n', '\r']);
        for mut s in in_line(body) {
            let rest = |r: Range<usize>| start + r.start..start + r.end;
            // A `\` at the end is a line break before the caption under it (`caption.rs`).
            let tail = body[s.whole.end..].trim_matches(|c: char| c.is_whitespace() || c == '\u{200c}');
            let around = body[..s.whole.start].trim().is_empty() && (tail.is_empty() || tail == "\\");
            s.alone = around;
            s.whole = rest(s.whole);
            s.href = rest(s.href);
            s.alt = rest(s.alt);
            out.push(s);
        }
    }
    out
}

/// `text` with a space for every byte of its code and of what a `\\` takes the meaning from, so each place stays.
pub fn without_code(text: &str) -> String {
    let (mut out, mut lines) = (Vec::with_capacity(text.len()), Hosted::default());
    for line in text.split_inclusive('\n') {
        let b = line.as_bytes();
        let blank = |out: &mut Vec<u8>, of: &[u8]| {
            out.extend(of.iter().map(|c| if *c == b'\n' { b'\n' } else { b' ' }));
        };
        if matches!(lines.of(line), Kind::Fence | Kind::Indented) {
            blank(&mut out, b);
            continue;
        }
        let mut i = 0;
        while i < b.len() {
            let n = b[i..].iter().take_while(|c| **c == b'`').count();
            let end = match b[i] {
                b'\\' if b.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i + 2,
                b'`' => closing_ticks(b, i + n, n).unwrap_or(i + n),
                _ => {
                    out.push(b[i]);
                    i += 1;
                    continue;
                }
            };
            blank(&mut out, &b[i..end]);
            i = end;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// The address of every picture and recording somebody wrote in `text`, in reading order: what it shows, a tag over more
/// than one line, one by its name, and a bare address with a space in it, which a host shows as plain words.
pub fn written(text: &str) -> Vec<Range<usize>> {
    let seen = without_code(text);
    let mut all: Vec<Range<usize>> = scan(text).into_iter().map(|s| s.href).collect();
    let more: Vec<_> = tags(&seen).into_iter().chain(spaced(&seen)).chain(by_name(&seen)).collect();
    for at in more {
        if !all.iter().any(|a| a.start < at.end && at.start < a.end) {
            all.push(at);
        }
    }
    all.sort_by_key(|at| at.start);
    all
}

/// The `src` and the `poster` of every `<img>`, `<video>` and `<source>`, over line ends too.
pub fn tags(text: &str) -> Vec<Range<usize>> {
    let named = |at: &usize| ["<img", "<video", "<source"].iter().any(|t| starts_word(&text[*at..], t));
    let of = |at: usize| {
        let inside = &text[at..tag_end(text, at).unwrap_or(at)];
        let value = |name| attr(inside, name).filter(|v| !v.is_empty()).map(|v| at + v.start..at + v.end);
        ["src", "poster"].into_iter().filter_map(value).collect::<Vec<_>>()
    };
    text.match_indices('<').map(|(at, _)| at).filter(named).flat_map(of).collect()
}

/// Where the tag at `at` ends. A `>` in a quoted value is that value's.
fn tag_end(text: &str, at: usize) -> Option<usize> {
    let mut quote = None;
    let end = text[at..].char_indices().find(|(i, c)| {
        match (quote, c) {
            (Some(q), c) if q == *c => quote = None,
            (None, '"' | '\'') if text[at..at + i].trim_end().ends_with('=') => quote = Some(*c),
            (None, '>') => return true,
            _ => {}
        }
        false
    });
    end.map(|(i, _)| at + i + 1)
}

/// An address without the `"title"` after it.
fn without_title(address: &str) -> &str {
    let title = |quote: char| address.strip_suffix(quote)?.rfind(quote);
    ['"', '\''].into_iter().find_map(title).map_or(address, |at| address[..at].trim_end())
}

/// The address of every `[name]: …` that a picture of `text` is shown by: `![words][name]`, or `![name]`.
fn by_name(text: &str) -> Vec<Range<usize>> {
    let name = |(at, _): (usize, &str)| {
        let (words, rest) = text[at + 2..].split_once(']')?;
        let named = rest.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(name, _)| name);
        Some(named.filter(|n| !n.trim().is_empty()).unwrap_or(words).trim().to_lowercase())
    };
    let names: std::collections::HashSet<String> = text.match_indices("![").filter_map(name).collect();
    let mut at = 0;
    let defined = text.split_inclusive('\n').filter_map(|line| {
        let start = at;
        at += line.len();
        let (name, rest) = line.trim_start().strip_prefix('[')?.split_once("]:")?;
        names.contains(&name.trim().to_lowercase()).then_some(())?;
        let address = rest.trim_start();
        let from = start + line.len() - address.len();
        let address = address.trim_end();
        match address.strip_prefix('<') {
            Some(inside) => Some(from + 1..from + 1 + inside.find('>')?),
            None => Some(from..from + without_title(address).len()),
        }
    });
    defined.filter(|at| !at.is_empty()).collect()
}

/// What stands between the parentheses of every `![…](…)`, without its title.
fn spaced(text: &str) -> Vec<Range<usize>> {
    let closes = |part: &str, open: char, close: char| {
        let mut deep = 0;
        part.find(|c| {
            deep += i32::from(c == open) - i32::from(c == close);
            deep < 0
        })
    };
    let one = |(at, _): (usize, &str)| {
        let block = &text[at..at + text[at..].find("\n\n").unwrap_or(text.len() - at)];
        let from = 2 + closes(&block[2..], '[', ']')? + 1;
        let inside = block[from..].strip_prefix('(')?;
        let inside = &inside[..closes(inside, '(', ')')?];
        let from = from + 1 + inside.len() - inside.trim_start().len();
        let inside = without_title(inside.trim());
        let bracketed = inside.strip_prefix('<').and_then(|s| s.strip_suffix('>'));
        let from = at + from + usize::from(bracketed.is_some());
        let inside = bracketed.unwrap_or(inside);
        (!inside.is_empty()).then_some(from..from + inside.len())
    };
    text.match_indices("![").filter_map(one).collect()
}

/// Puts a new link where an old one stood, in angle brackets when the new one has a space or a
/// parenthesis that would end a bare Markdown link and the old one stood bare.
pub fn put_href(text: &mut String, href: Range<usize>, link: &str) {
    let bracketed = text[..href.start].ends_with('<') && text[href.end..].starts_with('>');
    let markdown = text[..href.start].ends_with('(') || text[..href.start].ends_with('<');
    text.replace_range(href, &if !bracketed && markdown { bare(link) } else { link.into() });
}

/// A link as it stands in Markdown: in angle brackets when a space or parenthesis in it would end it.
pub(super) fn bare(link: &str) -> std::borrow::Cow<'_, str> {
    if link.contains([' ', '(', ')', '<', '>']) { format!("<{link}>").into() } else { link.into() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A fence or a line inside one.
    Fence,
    /// Code by its indent: after a blank line, and no list's.
    Indented,
    Blank,
    Words,
}

/// Says of each line of a text, from the first on, what the page draws it as. A fence opens and closes at any depth.
#[derive(Clone, Copy, Default)]
pub(super) struct Lines {
    fence: Option<(char, usize)>,
    after_words: bool,
    indented: bool,
    in_list: bool,
}

impl Lines {
    pub(super) fn of(&mut self, line: &str) -> Kind {
        let body = line.trim_end_matches(['\n', '\r']);
        let lead = body.len() - body.trim_start_matches(' ').len();
        let trimmed = body.trim_start();
        if let Some(fence) = self.fence {
            if closes(fence, trimmed) {
                self.fence = None;
            }
            return Kind::Fence;
        }
        if let Some((c, n)) = run(trimmed).filter(|(_, n)| *n >= 3) {
            self.fence = Some((c, n));
            (self.after_words, self.indented) = (true, false);
            return Kind::Fence;
        }
        if blank(body) {
            (self.after_words, self.indented) = (false, false);
            return Kind::Blank;
        }
        let deep = body.starts_with('\t') || lead >= 4;
        self.indented = deep && !self.in_list && (!self.after_words || self.indented);
        if !deep {
            self.in_list = list_item(trimmed) || self.in_list && self.after_words;
        }
        self.after_words = true;
        if self.indented { Kind::Indented } else { Kind::Words }
    }
}

/// The backticks or tildes `line` starts with.
fn run(line: &str) -> Option<(char, usize)> {
    let c = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    Some((c, line.chars().take_while(|x| *x == c).count()))
}

fn closes((c, n): (char, usize), line: &str) -> bool {
    run(line).is_some_and(|(with, m)| with == c && m >= n && line[m..].trim().is_empty())
}

fn blank(line: &str) -> bool {
    line.trim().trim_matches('\u{200c}').is_empty()
}

/// Says of each line of a text, from the first on, what a host reads it as (CommonMark): first come the quotes and the
/// list items it stands in, and code is code by its depth in those.
#[derive(Default)]
struct Hosted {
    around: Vec<Around>,
    fence: Option<(char, usize)>,
    /// A paragraph is open, which an indented line goes on with.
    words: bool,
    /// The last line only began a list item, which ends where a blank one follows.
    bare: bool,
}

enum Around {
    Quote,
    /// By how far its text stands in.
    Item(usize),
}

impl Around {
    /// What `line` has within, where it still is.
    fn within<'a>(&self, line: &'a str) -> Option<&'a str> {
        match self {
            Self::Quote => of_quote(line),
            Self::Item(_) if line.trim().is_empty() => Some(""),
            Self::Item(n) => (lead(line) >= *n).then(|| &line[*n..]),
        }
    }
}

fn lead(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn of_quote(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ').strip_prefix('>').filter(|_| lead(line) < 4)?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

/// How far the text of the list item stands in that `line` starts, and that text. Only one that has a text and no
/// number over 1 ends a paragraph.
fn of_item(line: &str, in_words: bool) -> Option<(usize, &str)> {
    let text = line.trim_start_matches(' ');
    (lead(line) < 4 && list_item(text)).then_some(())?;
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let rest = &text[digits + 1..];
    let empty = rest.trim().is_empty();
    (digits < 10 && !(in_words && (empty || digits > 0 && text[..digits].parse() != Ok(1)))).then_some(())?;
    let gap = if empty || lead(rest) > 4 { 1 } else { lead(rest) };
    Some((lead(line) + digits + 1 + gap, rest.get(gap..).unwrap_or_default()))
}

impl Hosted {
    fn of(&mut self, line: &str) -> Kind {
        let line = untabbed(line.trim_end_matches(['\n', '\r']));
        let (mut rest, mut held) = (line.as_str(), 0);
        while let Some(inside) = self.around.get(held).and_then(|a| a.within(rest)) {
            (rest, held) = (inside, held + 1);
        }
        let all = held == self.around.len();
        if let Some(fence) = self.fence.filter(|_| all) {
            if lead(rest) < 4 && closes(fence, rest.trim_start()) {
                self.fence = None;
            }
            return Kind::Fence;
        }
        self.fence = None;
        if std::mem::take(&mut self.bare) && all && blank(rest) {
            self.around.pop();
        }
        let mut new = Vec::new();
        loop {
            if let Some(inside) = of_quote(rest) {
                new.push(Around::Quote);
                rest = inside;
            } else if let Some((n, inside)) = of_item(rest, self.words && all && new.is_empty()) {
                new.push(Around::Item(n));
                rest = inside;
            } else {
                break;
            }
        }
        let text = rest.trim_start();
        let fence =
            run(text).filter(|(c, n)| *n >= 3 && lead(rest) < 4 && (*c != '`' || !text[*n..].contains('`')));
        // A paragraph goes on without the marks of what it stands in.
        let goes_on = self.words && new.is_empty() && fence.is_none() && !blank(rest) && !ends_itself(rest);
        if !all && goes_on {
            return Kind::Words;
        }
        let bare = matches!(new.last(), Some(Around::Item(_)));
        if !all || !new.is_empty() {
            self.around.truncate(held);
            self.around.append(&mut new);
            self.words = false;
        }
        if blank(rest) {
            self.bare = bare;
            self.words = false;
            return Kind::Blank;
        }
        if fence.is_some() {
            (self.fence, self.words) = (fence, false);
            return Kind::Fence;
        }
        if lead(rest) >= 4 && !self.words {
            return Kind::Indented;
        }
        self.words = !ends_itself(rest);
        Kind::Words
    }
}

fn ends_itself(line: &str) -> bool {
    let text = line.trim();
    let hashes = text.len() - text.trim_start_matches('#').len();
    let heading = (1..=6).contains(&hashes) && text[hashes..].chars().next().is_none_or(|c| c == ' ');
    let marks: String = text.chars().filter(|c| *c != ' ').collect();
    let rule = marks.len() >= 3 && ['-', '*', '_'].iter().any(|m| marks.chars().all(|c| c == *m));
    lead(line) < 4 && (heading || rule)
}

/// `line` with each tab as the spaces up to the next fourth place.
fn untabbed(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for c in line.chars() {
        let wide = if c == '\t' { 4 - at % 4 } else { 1 };
        out.extend(std::iter::repeat_n(if c == '\t' { ' ' } else { c }, wide));
        at += wide;
    }
    out
}

pub(super) fn list_item(line: &str) -> bool {
    let bullet = line.strip_prefix(['-', '*', '+']).is_some_and(|r| r.starts_with(' ') || r.is_empty());
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let numbered = digits > 0
        && line[digits..].strip_prefix(['.', ')']).is_some_and(|r| r.starts_with(' ') || r.is_empty());
    bullet || numbered
}

/// The media of one line that is no code, with ranges into the line.
fn in_line(line: &str) -> Vec<Shown> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => {
                let n = b[i..].iter().take_while(|c| **c == b'`').count();
                i = closing_ticks(b, i + n, n).unwrap_or(i + n);
            }
            b'!' if b.get(i + 1) == Some(&b'[') => match markdown(line, i) {
                Some(s) => {
                    i = s.whole.end;
                    out.push(s);
                }
                None => i += 2,
            },
            b'<' => match tag(line, i) {
                Some(s) => {
                    i = s.whole.end;
                    out.push(s);
                }
                None => i += 1,
            },
            _ => i += 1,
        }
    }
    out
}

pub(super) fn closing_ticks(b: &[u8], from: usize, n: usize) -> Option<usize> {
    let mut i = from;
    while i < b.len() {
        if b[i] == b'`' {
            let m = b[i..].iter().take_while(|c| **c == b'`').count();
            if m == n {
                return Some(i + m);
            }
            i += m;
        } else {
            i += 1;
        }
    }
    None
}

fn markdown(line: &str, at: usize) -> Option<Shown> {
    let b = line.as_bytes();
    let mut i = at + 2;
    let mut depth = 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 || b.get(i + 1) != Some(&b'(') {
        return None;
    }
    let alt = at + 2..i;
    i += 2;
    while b.get(i) == Some(&b' ') {
        i += 1;
    }
    let href = if b.get(i) == Some(&b'<') {
        let end = i + 1 + line[i + 1..].find(['>', '<'])?;
        (b[end] == b'>').then_some(())?;
        let r = i + 1..end;
        i = end + 1;
        r
    } else {
        let from = i;
        let mut parens = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 1,
                b'(' => parens += 1,
                b')' if parens == 0 => break,
                b')' => parens -= 1,
                c if c.is_ascii_whitespace() => break,
                _ => {}
            }
            i += 1;
        }
        from..i.min(b.len())
    };
    if href.is_empty() {
        return None;
    }
    while b.get(i) == Some(&b' ') {
        i += 1;
    }
    if let Some(&q) = b.get(i).filter(|q| matches!(q, b'"' | b'\'' | b'(')) {
        let close = if q == b'(' { b')' } else { q };
        let mut end = i + 1;
        while *b.get(end)? != close {
            end += if b[end] == b'\\' { 2 } else { 1 };
        }
        i = end + 1;
        while b.get(i) == Some(&b' ') {
            i += 1;
        }
    }
    (b.get(i) == Some(&b')')).then_some(())?;
    i += 1;
    if let Some(end) = attributes(&line[i..]) {
        i += end;
    }
    Some(Shown { syntax: Syntax::Markdown, whole: at..i, href, alt, alone: false })
}

/// The length of the attribute block at the start of `rest`, the picture's own: Bitbucket's
/// `{: data-width='50' }`, or GitLab's `{width=600 height=338}`.
pub fn attributes(rest: &str) -> Option<usize> {
    let end = rest.strip_prefix('{')?.find('}')? + 2;
    let inner = &rest[1..end - 1];
    let pairs = !inner.trim().is_empty() && inner.split_whitespace().all(|t| t.contains('='));
    (inner.starts_with(':') || pairs).then_some(end)
}

fn tag(line: &str, at: usize) -> Option<Shown> {
    let rest = &line[at..];
    let syntax = match () {
        _ if starts_word(rest, "<img") => Syntax::Img,
        _ if starts_word(rest, "<video") => Syntax::Video,
        _ => return None,
    };
    let end = tag_end(line, at)?;
    let inside = &line[at..end];
    let src = attr(inside, "src")?;
    let href = at + src.start..at + src.end;
    let whole_end = match syntax {
        Syntax::Video => line[end..].find("</video>").map_or(end, |e| end + e + "</video>".len()),
        _ => end,
    };
    Some(Shown { syntax, whole: at..whole_end, href, alt: at..at, alone: false })
}

fn starts_word(s: &str, word: &str) -> bool {
    s.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
        && s.as_bytes().get(word.len()).is_some_and(u8::is_ascii_whitespace)
}

pub(super) fn attr(tag: &str, name: &str) -> Option<Range<usize>> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name).map(|i| from + i) {
        from = i + name.len();
        let before = lower.as_bytes().get(i.wrapping_sub(1)).is_some_and(|c| c.is_ascii_whitespace());
        let rest = lower[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        if !before {
            continue;
        }
        let rest = rest.trim_start();
        let start = tag.len() - rest.len();
        let q = rest.as_bytes().first().copied()?;
        return match q {
            b'"' | b'\'' => {
                let end = start + 1 + tag[start + 1..].find(q as char)?;
                Some(start + 1..end)
            }
            _ => {
                let end = start + tag[start..].find(|c: char| c.is_whitespace() || c == '>')?;
                Some(start..end)
            }
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_with_a_space_goes_in_angle_brackets_only_where_it_needs_them() {
        let mut t = String::from("![a](x.png \"t\") <img src=\"y.png\"> ![b](<z.png>)");
        let shown = scan(&t);
        for (s, link) in shown.iter().rev().zip(["c d.png", "e f.png", "g h.png"]) {
            put_href(&mut t, s.href.clone(), link);
        }
        assert_eq!(t, "![a](<g h.png> \"t\") <img src=\"e f.png\"> ![b](<c d.png>)");
        assert!(scan(&t).iter().zip(["g h.png", "e f.png", "c d.png"]).all(|(s, l)| s.target(&t) == l));
    }

    #[test]
    fn a_letter_of_two_bytes_after_a_tag_is_no_mistake() {
        assert_eq!(targets("Foo<p>\u{e9} <im\u{e9} <img src=\"a.png\">"), ["a.png"]);
    }

    fn targets(text: &str) -> Vec<&str> {
        scan(text).iter().map(|s| s.target(text)).collect()
    }

    #[test]
    fn markdown_tags_titles_brackets_and_attributes_are_read() {
        let text = "![a](one.png)\n![b](<two shots.png> \"Two\")\n![c](https://h/x(1).png 'T'){: data-width='50' }\n<img width=\"4\" src=\"three.png\">\n<video src='four.mp4' controls></video>";
        assert_eq!(
            targets(text),
            ["one.png", "two shots.png", "https://h/x(1).png", "three.png", "four.mp4"]
        );
        assert!(scan(text).iter().all(|s| s.alone));
        let c = &scan(text)[2];
        assert!(text[c.whole.clone()].ends_with("{: data-width='50' }"));
    }

    #[test]
    fn code_shows_nothing() {
        let text = "`![a](in-span.png)` and ``![b](`two`.png)``\n\n```md\n![c](fenced.png)\n\n![d](still.png)\n```\n\n    ![e](indented.png)\n\n~~~~\n![f](tilde.png)\n~~~\n~~~~\n![g](out.png) and \\![h](escaped.png)";
        assert_eq!(targets(text), ["out.png"]);
        assert!(!scan(text)[0].alone);
    }

    #[test]
    fn a_list_s_indented_line_is_no_code() {
        let text = "- item\n\n    ![a](in-list.png)\n";
        assert_eq!(targets(text), ["in-list.png"]);
    }

    #[test]
    fn a_line_with_words_beside_is_not_alone() {
        let text = "See ![a](x.png) here\n  ![b](y.png)  \n";
        let s = scan(text);
        assert_eq!((s[0].alone, s[1].alone), (false, true));
        assert_eq!(s[0].alt(text), "a");
    }

    #[test]
    fn broken_shapes_show_nothing() {
        for text in
            ["![a](", "![a]", "![a](<x.png)", "![a]()", "<img>", "<imgsrc=\"x.png\">", "![a](x.png \"t)"]
        {
            assert!(scan(text).is_empty(), "{text}");
        }
    }
}
