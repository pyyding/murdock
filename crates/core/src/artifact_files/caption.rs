//! A picture with its caption: one reader, and one writer for each host's form.
//!
//! A caption is markdown, and moves between forms as markdown: a link or a bold word stays one.
//! - Bitbucket keeps a caption in the picture's `{: … }` as `data-caption='…'`. Its value is
//!   markdown: markup is written as it is, and a literal markup character or HTML character as an
//!   entity, `&amp; &lt; &gt; &quot;` by name and the rest as `&#N;`, as Bitbucket's own editor
//!   writes it. A local pull request takes Bitbucket's form until it is pushed.
//! - GitHub and GitLab have no caption of their own. There it is the emphasised line under the
//!   picture, joined to it by a `\` line break, and a paragraph of its own: the markdown as it is,
//!   between `*` or, when that would close early, `_`.
//!
//! Only to be shown is a caption read as plain words ([`read`]): its markup dropped, a link its
//! words. A title is no caption: a host shows it only when the pointer rests on the picture. Only
//! a picture alone on its line takes a caption, as only there does a host show one under it.
//! Setting one writes the form the host shows, and takes the title away.

use super::scan::{Shown, Syntax, scan};
use crate::forge::ProviderKind;
use std::ops::Range;

/// How a host writes a caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Bitbucket's `data-caption`, and a local pull request's, which takes Bitbucket's shape.
    Attr,
    /// The emphasised line under the picture.
    Line,
}

impl Style {
    pub fn of(kind: ProviderKind) -> Style {
        match kind {
            ProviderKind::GitHub | ProviderKind::GitLab => Style::Line,
            ProviderKind::Bitbucket | ProviderKind::Local => Style::Attr,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Attr,
    Line,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    pub form: Form,
    /// The caption as written, encoded for its form.
    pub text: Range<usize>,
    /// What goes when it is taken away.
    pub whole: Range<usize>,
}

/// A caption as it is kept: one line, its spaces run together.
pub fn normal(caption: &str) -> String {
    caption.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The form a caption set on `s` is written in for `style`: Bitbucket's needs a markdown picture
/// with no attributes of GitLab's.
pub fn form_for(text: &str, s: &Shown, style: Style) -> Form {
    let gitlab = block(text, s).is_some_and(|b| !text[b].starts_with("{:"));
    match style {
        Style::Attr if s.syntax == Syntax::Markdown && !gitlab => Form::Attr,
        _ => Form::Line,
    }
}

/// Where the caption of `s`, a picture of `text`, is written.
pub fn find(text: &str, s: &Shown) -> Option<Caption> {
    attr(text, s).or_else(|| line(text, s))
}

/// The caption of `s`, as plain words to show; none when it is empty.
pub fn read(text: &str, s: &Shown) -> Option<String> {
    source(text, s).map(|md| plain(&md)).filter(|c| !c.is_empty())
}

/// The caption of `s` as markdown, the same whichever form holds it.
pub fn source(text: &str, s: &Shown) -> Option<String> {
    let c = find(text, s)?;
    let raw = &text[c.text];
    Some(match c.form {
        Form::Attr => attr_to_markdown(raw),
        Form::Line => raw.to_string(),
    })
}

/// The markdown source of the one picture's caption in `chunk`, for the editor to show and take.
pub fn source_of_chunk(chunk: &str) -> Option<String> {
    source(chunk, scan(chunk).first()?)
}

/// Markdown that shows `words` as they are, for a caption given as plain words.
pub fn words(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for (i, c) in words.char_indices() {
        let escaped = match c {
            '&' => entity_like(&words[i + 1..]),
            c => "\\`*_[]<~!|".contains(c),
        };
        if escaped {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The caption of the one picture of `chunk`, a picture's line and the caption line under it.
pub fn of_chunk(chunk: &str) -> Option<String> {
    read(chunk, scan(chunk).first()?)
}

/// Whether `next` is the caption line under `picture`, a line holding a picture alone.
pub fn is_caption_line(picture: &str, next: &str) -> bool {
    let both = format!("{picture}\n{next}");
    scan(&both).first().and_then(|s| line(&both, s)).is_some()
}

/// `text` with the caption of `s` set to `caption`, markdown, in the form `style` names, and the
/// picture's title taken away; an empty caption takes the caption away and leaves the title. A
/// picture among words takes none, and the text is returned as it is.
pub fn set(text: &str, s: &Shown, style: Style, caption: &str) -> String {
    let caption = normal(caption);
    if !s.alone {
        return text.to_string();
    }
    let mut out = text.to_string();
    if let Some(c) = find(text, s) {
        if caption.is_empty() || c.form != form_for(text, s, style) {
            out.replace_range(c.whole, "");
        } else {
            match c.form {
                Form::Attr => out.replace_range(c.text, &markdown_to_attr(&caption)),
                Form::Line => out.replace_range(c.text.start - 1..c.text.end + 1, &line_body(&caption)),
            }
            return without_title(&out, s.whole.start);
        }
    }
    if caption.is_empty() {
        return out;
    }
    out = without_title(&out, s.whole.start);
    let Some(s) = at(&out, s.whole.start) else { return out };
    let (at, put) = place(&out, &s, form_for(&out, &s, style), &caption);
    out.insert_str(at, &put);
    out
}

/// The chunk of one picture with its caption set; a chunk with no picture is returned as it is.
pub fn set_chunk(chunk: &str, style: Style, caption: &str) -> String {
    match scan(chunk).first() {
        Some(s) => set(chunk, s, style, caption),
        None => chunk.to_string(),
    }
}

/// `text` in the form `style`'s host draws: each caption moved to its form, and for a host with
/// no attribute lists, Bitbucket's `{: … }` taken off every picture.
pub fn restyle(text: &str, style: Style) -> String {
    let mut out = text.to_string();
    for k in (0..scan(text).len()).rev() {
        let Some(s) = scan(&out).get(k).cloned() else { continue };
        let moved = find(&out, &s).filter(|c| c.form != form_for(&out, &s, style));
        let caption = moved.as_ref().and_then(|_| source(&out, &s)).map(|c| normal(&c));
        if let Some(c) = &moved {
            out.replace_range(c.whole.clone(), "");
        }
        if style == Style::Line
            && let Some(s) = at(&out, s.whole.start)
            && let Some(b) = block(&out, &s).filter(|b| out[b.clone()].starts_with("{:"))
        {
            out.replace_range(b, "");
        }
        if let Some(caption) = caption.filter(|c| !c.is_empty())
            && let Some(s) = at(&out, s.whole.start)
        {
            let (at, put) = place(&out, &s, form_for(&out, &s, style), &caption);
            out.insert_str(at, &put);
        }
    }
    out
}

/// The picture of `text` that starts at `start`.
fn at(text: &str, start: usize) -> Option<Shown> {
    scan(text).into_iter().find(|s| s.whole.start == start)
}

fn without_title(text: &str, start: usize) -> String {
    let mut out = text.to_string();
    if let Some(s) = at(text, start)
        && let Some(t) = title(text, &s)
    {
        out.replace_range(t, "");
    }
    out
}

fn place(text: &str, s: &Shown, form: Form, caption: &str) -> (usize, String) {
    match form {
        Form::Attr => {
            let put = format!("data-caption='{}'", markdown_to_attr(caption));
            match block(text, s).filter(|b| text[b.clone()].starts_with("{:")) {
                Some(b) => (b.start + text[b.start..b.end - 1].trim_end().len(), format!(" {put}")),
                None => (s.whole.end, format!("{{: {put} }}")),
            }
        }
        Form::Line => {
            // The text's own line ending, and a paragraph of its own: words straight under it
            // would join the caption's line on the host.
            let eol = end_of_line(text, s.whole.end);
            let nl = if text[..eol].ends_with('\r') { "\r\n" } else { "\n" };
            let end = eol + 1 - nl.len();
            let next_blank = eol >= text.len() || text[eol + 1..end_of_line(text, eol + 1)].trim().is_empty();
            let after = if next_blank { "" } else { nl };
            let put = line_body(caption);
            match tail(text, s) == "\\" {
                true => (end, format!("{nl}{put}{after}")),
                false => (end, format!("\\{nl}{put}{after}")),
            }
        }
    }
}

fn end_of_line(text: &str, from: usize) -> usize {
    text[from..].find('\n').map_or(text.len(), |k| from + k)
}

fn tail<'a>(text: &'a str, s: &Shown) -> &'a str {
    text[s.whole.end..end_of_line(text, s.whole.end)]
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{200c}')
}

/// The attribute block after a markdown picture: Bitbucket's `{: … }` or GitLab's `{width=…}`.
fn block(text: &str, s: &Shown) -> Option<Range<usize>> {
    if s.syntax != Syntax::Markdown {
        return None;
    }
    let seg = &text[s.href.end..s.whole.end];
    let k = seg.rfind('{').filter(|_| seg.ends_with('}'))?;
    let b = s.href.end + k..s.whole.end;
    text[..b.start].ends_with(')').then_some(b)
}

fn attr(text: &str, s: &Shown) -> Option<Caption> {
    let block = block(text, s).filter(|b| text[b.clone()].starts_with("{:"))?;
    let inner = &text[block.clone()];
    let b = inner.as_bytes();
    let k = inner.find("data-caption")?;
    let mut i = k + "data-caption".len();
    let skip = |i: &mut usize| {
        while b.get(*i) == Some(&b' ') {
            *i += 1;
        }
    };
    skip(&mut i);
    (b.get(i) == Some(&b'=')).then_some(())?;
    i += 1;
    skip(&mut i);
    let q = *b.get(i).filter(|q| matches!(q, b'\'' | b'"'))?;
    let end = i + 1 + inner[i + 1..].find(q as char)?;
    let mut from = k;
    while from > 2 && b[from - 1] == b' ' {
        from -= 1;
    }
    let left = format!("{}{}", &inner[2..from], &inner[end + 1..inner.len() - 1]);
    let whole = match left.trim().is_empty() {
        true => block.clone(),
        false => block.start + from..block.start + end + 1,
    };
    Some(Caption { form: Form::Attr, text: block.start + i + 1..block.start + end, whole })
}

fn line(text: &str, s: &Shown) -> Option<Caption> {
    if !s.alone || tail(text, s) != "\\" {
        return None;
    }
    let eol = end_of_line(text, s.whole.end);
    let slash = s.whole.end + text[s.whole.end..eol].find('\\')?;
    let next = eol + 1;
    if next > text.len() {
        return None;
    }
    let next_end = end_of_line(text, next);
    let raw = text[next..next_end].trim_end_matches('\r');
    let lead = raw.len() - raw.trim_start().len();
    let body = raw.trim();
    let c = body.chars().next().filter(|c| matches!(c, '*' | '_'))?;
    let inner = body.get(1..body.len().checked_sub(1)?)?;
    let closes = body.len() >= 3 && body.ends_with(c) && even_slashes(&body[..body.len() - 1]);
    let tight = !inner.starts_with(char::is_whitespace) && !inner.ends_with(char::is_whitespace);
    if !closes || !tight || inner.starts_with(c) {
        return None;
    }
    let start = next + lead + 1;
    Some(Caption { form: Form::Line, text: start..start + inner.len(), whole: slash..next + raw.len() })
}

/// Whether the character after `before` stands unescaped: an even run of `\` ends `before`.
fn even_slashes(before: &str) -> bool {
    before.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 0
}

/// The title of a markdown picture, with the spaces before it: what goes when it is taken away.
fn title(text: &str, s: &Shown) -> Option<Range<usize>> {
    if s.syntax != Syntax::Markdown {
        return None;
    }
    let b = text.as_bytes();
    let from = s.href.end + usize::from(b.get(s.href.end) == Some(&b'>'));
    let mut i = from;
    while b.get(i) == Some(&b' ') {
        i += 1;
    }
    let q = *b.get(i).filter(|q| matches!(q, b'"' | b'\'' | b'('))?;
    let close = if q == b'(' { b')' } else { q };
    let mut end = i + 1;
    while end < s.whole.end && !(b[end] == close && even_slashes(&text[i + 1..end])) {
        end += 1;
    }
    (end < s.whole.end && i > from).then_some(from..end + 1)
}

/// The caption's line under a picture: its markdown between `*`, or `_` where a `*` at either end
/// would close it early; failing both, its plain words.
fn line_body(md: &str) -> String {
    let clash = |c: char| md.starts_with(c) || md.ends_with(c) && even_slashes(&md[..md.len() - 1]);
    let open = !even_slashes(md);
    match ['*', '_'].into_iter().find(|c| !clash(*c)).filter(|_| !open) {
        Some(c) => format!("{c}{md}{c}"),
        None => format!("*{}*", words(&plain(md))),
    }
}

/// Bitbucket's value for a caption's markdown, as its editor writes it: a character markdown
/// escapes, or HTML's, as an entity, `&amp; &lt; &gt; &quot;` by name, the rest as `&#N;`.
fn markdown_to_attr(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut chars = md.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let (c, escaped) = match c {
            '\\' => match chars.next_if(|(_, n)| n.is_ascii_punctuation()) {
                Some((_, n)) => (n, true),
                None => (c, false),
            },
            c => (c, false),
        };
        match c {
            '&' if !escaped && entity_like(&md[i + 1..]) => out.push('&'),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' | '{' | '}' => out.push_str(&format!("&#{};", c as u32)),
            c if escaped => out.push_str(&format!("&#{};", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// The markdown a Bitbucket value stands for: an entity of a markdown character becomes its `\`
/// escape, one of a character markdown leaves alone the character.
fn attr_to_markdown(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while let Some(c) = raw[i..].chars().next() {
        if c == '&'
            && let Some((ch, used)) = entity(&raw[i..])
        {
            match ch {
                '&' if entity_like(&raw[i + used..]) => out.push_str("\\&"),
                '&' | '>' | '"' | '\'' | '{' | '}' => out.push(ch),
                c if c.is_ascii_punctuation() => {
                    out.push('\\');
                    out.push(c);
                }
                c => out.push(c),
            }
            i += used;
            continue;
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Whether `&` followed by `rest` is an entity reference in markdown: a name or number, then `;`.
fn entity_like(rest: &str) -> bool {
    let Some(end) = rest.find(';').filter(|e| (1..=32).contains(e)) else { return false };
    let name = &rest[..end];
    match name.strip_prefix('#') {
        Some(n) => match n.strip_prefix(['x', 'X']) {
            Some(hex) => !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()),
            None => !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()),
        },
        None => {
            name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && name.chars().all(|c| c.is_ascii_alphanumeric())
        }
    }
}

/// The plain words of a caption's markdown: `\` escapes and entities become their characters, a
/// link its words, and the markup that was not escaped is dropped.
fn plain(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut prev: Option<char> = None;
    let mut link: Option<(usize, usize)> = None;
    let mut i = 0;
    while let Some(c) = md[i..].chars().next() {
        if let Some((close, end)) = link
            && i == close
        {
            link = None;
            i = end;
            continue;
        }
        if c == '\\'
            && let Some(n) = md[i + 1..].chars().next().filter(char::is_ascii_punctuation)
        {
            out.push(n);
            prev = Some(n);
            i += 2;
            continue;
        }
        if c == '&'
            && let Some((ch, used)) = entity(&md[i..])
        {
            out.push(ch);
            prev = Some(ch);
            i += used;
            continue;
        }
        if c == '['
            && link.is_none()
            && let Some(l) = link_at(md, i)
        {
            link = Some(l);
            i += 1;
            continue;
        }
        i += c.len_utf8();
        let next = md[i..].chars().next();
        let inside_word = prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric);
        let markup = matches!(c, '*' | '`' | '~') || (c == '_' && !inside_word);
        if !markup {
            out.push(c);
        }
        prev = Some(c);
    }
    normal(&out)
}

/// For a link `[words](address)` starting at `open`: where its `]` is, and where it ends.
fn link_at(md: &str, open: usize) -> Option<(usize, usize)> {
    let b = md.as_bytes();
    let mut i = open + 1;
    while i < b.len() && b[i] != b']' {
        match b[i] {
            b'[' => return None,
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    (b.get(i + 1) == Some(&b'(')).then_some(())?;
    let end = i + 2 + md[i + 2..].find(')')?;
    Some((i, end + 1))
}

/// The character an entity at the start of `s` stands for, and its length.
fn entity(s: &str) -> Option<(char, usize)> {
    let end = s.find(';').filter(|e| *e <= 10)?;
    let ch = crate::text::entity(&s[1..end]).filter(|c| *c != '\0')?;
    Some((ch, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caption(text: &str) -> Option<String> {
        read(text, scan(text).first()?)
    }

    #[test]
    fn each_form_is_read_as_plain_words() {
        let bb = "![a](https://x/1.png){: data-width='50' data-caption='Fig&#46; 1 &#42;old&#42; **new** &amp; snake&#95;case' }";
        assert_eq!(caption(bb).as_deref(), Some("Fig. 1 *old* new & snake_case"));
        assert_eq!(caption("![a](x.png)\\\n*The list, before*\n").as_deref(), Some("The list, before"));
        assert_eq!(caption("![a](x.png)\\\n*a user_name, `code`*").as_deref(), Some("a user_name, code"));
        assert_eq!(
            caption("![a](x.png)\\\n_See [the docs](https://x/d) and **this**_").as_deref(),
            Some("See the docs and this")
        );
        assert_eq!(caption("![a](x.png \"A title\")"), None, "a title is no caption");
        assert_eq!(caption("![a](x.png)\n*not joined*"), None);
        assert_eq!(caption("![a](x.png)\\\n**strong**"), None);
        assert_eq!(caption("![a](x.png)\\\n*foo\\*"), None, "an escaped closer closes nothing");
    }

    #[test]
    fn a_caption_is_written_in_its_host_s_form_and_taken_away_whole() {
        let pic = "Words.\n\n![a](https://x/1.png){: data-width='50' data-layout='center' }\n\nMore.";
        let s = &scan(pic)[0];
        let bb = set(pic, s, Style::Attr, &words("it's *new* & <b>"));
        assert_eq!(
            bb,
            "Words.\n\n![a](https://x/1.png){: data-width='50' data-layout='center' data-caption='it&#39;s &#42;new&#42; &amp; &lt;b&gt;' }\n\nMore."
        );
        assert_eq!(caption(&bb).as_deref(), Some("it's *new* & <b>"));
        assert_eq!(set(&bb, &scan(&bb)[0], Style::Attr, " "), pic);
        let plain = "![a](x.png)\n\nMore.";
        let gh = set(plain, &scan(plain)[0], Style::Line, &words("a_b [c]"));
        assert_eq!(gh, "![a](x.png)\\\n*a\\_b \\[c\\]*\n\nMore.");
        assert_eq!(caption(&gh).as_deref(), Some("a_b [c]"));
        assert_eq!(set(&gh, &scan(&gh)[0], Style::Line, ""), plain);
    }

    #[test]
    fn a_line_caption_is_a_paragraph_of_its_own_in_the_text_s_line_ending() {
        let text = "![a](x.png)\nThe list now sorts.";
        assert_eq!(set(text, &scan(text)[0], Style::Line, "c"), "![a](x.png)\\\n*c*\n\nThe list now sorts.");
        let crlf = "![a](x.png)\r\nNext.\r\n";
        assert_eq!(set(crlf, &scan(crlf)[0], Style::Line, "c"), "![a](x.png)\\\r\n*c*\r\n\r\nNext.\r\n");
        let bb = "![a](x.png){: data-caption='c' }\r\nNext.";
        assert_eq!(restyle(bb, Style::Line), "![a](x.png)\\\r\n*c*\r\n\r\nNext.");
    }

    #[test]
    fn setting_a_caption_writes_the_host_s_form_and_takes_the_title_away() {
        let titled = "![a](x.png \"old title\")";
        assert_eq!(set(titled, &scan(titled)[0], Style::Line, "new"), "![a](x.png)\\\n*new*");
        assert_eq!(set(titled, &scan(titled)[0], Style::Attr, "new"), "![a](x.png){: data-caption='new' }");
        let gitlab = "![image](/uploads/a/b.png){width=600 height=338}";
        assert_eq!(set(gitlab, &scan(gitlab)[0], Style::Line, "c"), format!("{gitlab}\\\n*c*"));
        let tag = "<img src=\"https://x/1.png\" width=\"300\">";
        assert_eq!(set(tag, &scan(tag)[0], Style::Attr, "c"), format!("{tag}\\\n*c*"));
        let among = "See ![a](x.png) here.";
        assert_eq!(set(among, &scan(among)[0], Style::Line, "c"), among, "no caption among words");
    }

    /// The shared corpus that the desktop and the phone read too: each reader finds the same caption.
    #[test]
    fn every_reader_finds_the_same_caption() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/captions/corpus.json");
        let corpus: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in corpus {
            let text = case["text"].as_str().unwrap();
            let want = case["caption"].as_str().map(str::to_string);
            assert_eq!(caption(text), want, "{}: {text:?}", case["says"]);
        }
    }

    #[test]
    fn a_caption_moves_between_forms_as_markdown() {
        let bb = "A\n\n![a](x.png){: data-width='50' data-caption='the **old** list &amp; [doc](https://x)' }\n\nB";
        let gh = restyle(bb, Style::Line);
        assert_eq!(gh, "A\n\n![a](x.png)\\\n*the **old** list & [doc](https://x)*\n\nB");
        assert_eq!(
            restyle(&gh, Style::Attr),
            "A\n\n![a](x.png){: data-caption='the **old** list &amp; [doc](https://x)' }\n\nB"
        );
        let ends = "![a](x.png)\\\n_See [the docs](https://x/d) and **this**_";
        let up = restyle(ends, Style::Attr);
        assert_eq!(up, "![a](x.png){: data-caption='See [the docs](https://x/d) and **this**' }");
        assert_eq!(restyle(&up, Style::Line), ends);
        let gitlab = "![a](x.png){width=600}\\\n*c*";
        assert_eq!(restyle(gitlab, Style::Line), gitlab, "GitLab's own size stays");
    }
}
