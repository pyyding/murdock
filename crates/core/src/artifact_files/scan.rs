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
    scan_as(text, Lines::default())
}

/// The same, where code is what the page draws as code.
pub fn scan_drawn(text: &str) -> Vec<Shown> {
    scan_as(text, Lines::drawn())
}

fn scan_as(text: &str, mut lines: Lines) -> Vec<Shown> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        if matches!(lines.of(line), Kind::Fence | Kind::Indented) {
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
    let (mut out, mut lines) = (Vec::with_capacity(text.len()), Lines::default());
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

/// Says of each line of a text, from the first on, what it is.
#[derive(Clone, Copy, Default)]
pub(super) struct Lines {
    /// As the page draws it, where a fence opens and closes at any depth. A host has it under four spaces.
    drawn: bool,
    fence: Option<(char, usize)>,
    after_words: bool,
    indented: bool,
    in_list: bool,
}

impl Lines {
    pub(super) fn drawn() -> Self {
        Self { drawn: true, ..Self::default() }
    }

    pub(super) fn of(&mut self, line: &str) -> Kind {
        let body = line.trim_end_matches(['\n', '\r']);
        let lead = body.len() - body.trim_start_matches(' ').len();
        let trimmed = body.trim_start();
        let fences = self.drawn || lead < 4;
        if let Some((c, n)) = self.fence {
            let run = trimmed.chars().take_while(|x| *x == c).count();
            if fences && run >= n && trimmed[run * c.len_utf8()..].trim().is_empty() {
                self.fence = None;
            }
            return Kind::Fence;
        }
        if fences && let Some(c) = trimmed.chars().next().filter(|c| matches!(c, '`' | '~')) {
            let n = trimmed.chars().take_while(|x| *x == c).count();
            if n >= 3 && (self.drawn || c != '`' || !trimmed[n..].contains('`')) {
                self.fence = Some((c, n));
                (self.after_words, self.indented) = (true, false);
                return Kind::Fence;
            }
        }
        if body.trim().trim_matches('\u{200c}').is_empty() {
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
    let end = at + rest.find('>')? + 1;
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
