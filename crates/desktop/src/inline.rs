use std::ops::Range;

use gpui::SharedString;
use murdock_core::forge::{Tracker, keys_beside_their_page, urls};

/// Text as it is read. The ranges are byte ranges into `text`, ordered and non-overlapping, as
/// `StyledText` requires.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prose {
    pub text: SharedString,
    pub code: Vec<Range<usize>>,
    pub links: Vec<(Range<usize>, SharedString)>,
    pub marks: Vec<(Range<usize>, Mark)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Strong,
    Em,
    Strike,
}

impl Prose {
    pub fn plain(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn linked(mut self, tracker: Option<&Tracker>) -> Self {
        let text = self.text.clone();
        let mut links: Vec<(Range<usize>, SharedString)> =
            urls(&text).into_iter().map(|r| (r.clone(), SharedString::from(text[r].to_string()))).collect();
        if let Some(tracker) = tracker {
            let inside_url =
                |r: &Range<usize>| links.iter().any(|(u, _)| u.start <= r.start && r.end <= u.end);
            let keys: Vec<(Range<usize>, SharedString)> = tracker
                .links(&text)
                .into_iter()
                .filter(|(r, _)| !inside_url(r))
                .map(|(r, url)| (r, url.into()))
                .collect();
            links.extend(keys);
        }
        let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
        links.retain(|(r, _)| {
            !self.code.iter().any(|c| overlaps(c, r)) && !self.links.iter().any(|(w, _)| overlaps(w, r))
        });
        self.links.extend(links);
        self.links.sort_by_key(|(r, _)| r.start);
        self
    }

    /// A key with its own page in brackets behind it reads as the key, which leads there. Only what is read changes:
    /// an editor has the words as they were written.
    fn with_keys_for_their_pages(self) -> Self {
        let clear = |r: &Range<usize>, to: &str| {
            let meets = |of: &Range<usize>| of.start < r.end && r.start < of.end;
            !self.code.iter().any(meets) && !self.links.iter().any(|(of, at)| meets(of) && at != to)
        };
        let mut found = keys_beside_their_page(&self.text);
        found.retain(|k| clear(&(k.key.start..k.said.end), &self.text[k.url.clone()]));
        if found.is_empty() {
            return self;
        }
        let kept = |at: &usize| !found.iter().any(|k| k.said.contains(at));
        let from: Vec<usize> = (0..self.text.len()).filter(kept).collect();
        let (mut text, mut at) = (String::with_capacity(from.len()), 0);
        for k in &found {
            text.push_str(&self.text[at..k.said.start]);
            at = k.said.end;
        }
        text.push_str(&self.text[at..]);
        let mut out = self.part(text, &from);
        for k in &found {
            let start = from.partition_point(|b| *b < k.key.start);
            let key = start..start + k.key.len();
            // One that covers it leads to the same page.
            if out.links.iter().any(|(r, _)| r.start <= key.start && key.end <= r.end) {
                continue;
            }
            out.links.retain(|(r, _)| r.end <= key.start || key.end <= r.start);
            out.links.push((key, self.text[k.url.clone()].to_string().into()));
        }
        out.links.sort_by_key(|(r, _)| r.start);
        out
    }

    /// Nothing where no line of it is longer than what is shown of one.
    pub fn with_long_lines_cut(&self) -> Option<Self> {
        use murdock_core::review::{LONGEST_LINE, shown_of};
        if !self.text.split('\n').any(|line| line.len() > LONGEST_LINE && shown_of(line).len() < line.len()) {
            return None;
        }
        const GOES_ON: &str = "\u{2026}";
        let (mut text, mut from, mut at) = (String::new(), Vec::new(), 0);
        for line in self.text.split_inclusive('\n') {
            let says = line.strip_suffix('\n').unwrap_or(line);
            let shown = shown_of(says);
            text.push_str(shown);
            from.extend(at..at + shown.len());
            if shown.len() < says.len() {
                text.push_str(GOES_ON);
                from.extend([at + says.len(); GOES_ON.len()]);
            }
            text.push_str(&line[says.len()..]);
            from.extend(at + says.len()..at + line.len());
            at += line.len();
        }
        Some(self.part(text, &from))
    }

    pub fn part(&self, text: String, from: &[usize]) -> Self {
        let cut = |r: &Range<usize>| {
            let end = |at: usize| from.partition_point(|b| *b < at);
            let r = end(r.start)..end(r.end);
            (!r.is_empty()).then_some(r)
        };
        Self {
            text: text.into(),
            code: self.code.iter().filter_map(cut).collect(),
            links: self.links.iter().filter_map(|(r, to)| Some((cut(r)?, to.clone()))).collect(),
            marks: self.marks.iter().filter_map(|(r, mark)| Some((cut(r)?, *mark))).collect(),
        }
    }
}

const MAX_TICKS: usize = 2;

pub fn parse(src: &str) -> Prose {
    let b = src.as_bytes();
    let mut text = String::with_capacity(src.len());
    let mut code = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'`' {
            let next = src[i..].find('`').map_or(b.len(), |n| i + n);
            text.push_str(&src[i..next]);
            i = next;
            continue;
        }
        i = code_span(src, i, &mut text, &mut code);
    }
    Prose { text: text.into(), code, ..Prose::default() }
}

/// Reads the code span whose ticks begin at `i`, or the ticks alone where nothing closes them. Says where it ends.
fn code_span(src: &str, i: usize, text: &mut String, code: &mut Vec<Range<usize>>) -> usize {
    let b = src.as_bytes();
    let open = ticks(b, i);
    let Some(at) = (open <= MAX_TICKS).then(|| closing(b, i + open, open)).flatten() else {
        text.push_str(&src[i..i + open]);
        return i + open;
    };
    let start = text.len();
    text.push_str(margin(&src[i + open..at]));
    if text.len() > start {
        code.push(start..text.len());
    }
    at + open
}

pub fn markdown(src: &str) -> Prose {
    let mut out = Prose::default();
    let mut text = String::with_capacity(src.len());
    spans(src, &mut text, &mut out, 0);
    out.text = text.into();
    out.code.sort_by_key(|r| r.start);
    out.links.sort_by_key(|(r, _)| r.start);
    out.with_keys_for_their_pages()
}

/// How many marks and links deep inline markdown is read: past it, the rest is shown as written.
/// A comment is the host's text and anybody's, and each level is a call.
const MAX_NEST: usize = 32;

// recursion: one call a mark or link deep, `MAX_NEST` at most; deep test:
// inline_nested_past_any_reason_reads_as_text
fn spans(src: &str, text: &mut String, out: &mut Prose, nest: usize) {
    if nest > MAX_NEST {
        text.push_str(src);
        return;
    }
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\\' && b.get(i + 1).is_some_and(u8::is_ascii_punctuation) {
            text.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if c == b'`' {
            i = code_span(src, i, text, &mut out.code);
            continue;
        }
        if let Some((mark, width, at)) = emphasis(src, i) {
            let start = text.len();
            spans(&src[i + width..at], text, out, nest + 1);
            out.marks.push((start..text.len(), mark));
            i = at + width;
            continue;
        }
        if let Some((words, address, end)) = bracket_link(src, i) {
            let start = text.len();
            spans(words, text, out, nest + 1);
            out.links.retain(|(r, _)| r.start < start);
            if text.len() > start {
                out.links.push((start..text.len(), address.to_string().into()));
            }
            i = end;
            continue;
        }
        if c == b'<'
            && let Some(len) = line_break(&src[i..])
        {
            text.push('\n');
            i += len;
            // The next line begins with its first letter, wherever the source went on.
            while b.get(i) == Some(&b' ') {
                i += 1;
            }
            // The source's own line end right after it is that same break.
            if b.get(i) == Some(&b'\n') {
                i += 1;
            }
            continue;
        }
        if c == b'<'
            && let Some(len) = src[i + 1..].find('>')
            && let address = &src[i + 1..i + 1 + len]
            && (address.starts_with("https://") || address.starts_with("http://"))
            && !address.contains(char::is_whitespace)
        {
            let start = text.len();
            text.push_str(address);
            out.links.push((start..text.len(), address.to_string().into()));
            i += len + 2;
            continue;
        }
        let from = i + src[i..].chars().next().map_or(1, char::len_utf8);
        let next = src[from..].find(['\\', '`', '*', '_', '~', '[', '!', '<']).map_or(b.len(), |n| from + n);
        text.push_str(&src[i..next]);
        i = next;
    }
}

/// How long the `<br>`, `<br/>` or `<br />` that `src` begins with is, in any case. Every host's
/// markdown takes it for a line break but Bitbucket's, and nobody writes it to read it.
fn line_break(src: &str) -> Option<usize> {
    if !src.as_bytes().get(1..3)?.eq_ignore_ascii_case(b"br") {
        return None;
    }
    let rest = src[3..].trim_start_matches(' ');
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    rest.starts_with('>').then(|| src.len() - rest.len() + 1)
}

fn emphasis(src: &str, i: usize) -> Option<(Mark, usize, usize)> {
    let b = src.as_bytes();
    let c = b[i];
    let (mark, width) = match c {
        b'~' if b.get(i + 1) == Some(&b'~') => (Mark::Strike, 2),
        b'*' | b'_' if b.get(i + 1) == Some(&c) => (Mark::Strong, 2),
        b'*' | b'_' => (Mark::Em, 1),
        _ => return None,
    };
    let word = |at: Option<&u8>| at.is_some_and(|ch| ch.is_ascii_alphanumeric() || *ch >= 0x80);
    let after = b.get(i + width);
    if after.is_none_or(u8::is_ascii_whitespace) || (c == b'_' && i > 0 && word(b.get(i - 1))) {
        return None;
    }
    // Compared as bytes: `at` walks bytes and can stand inside a wide character, which a
    // `&str` slice there would panic on; the delimiter is ASCII, so a match is on a boundary.
    let delim = &b[i..i + width];
    let mut at = i + width + 1;
    while at + width <= b.len() {
        if b[at] == b'`' {
            let n = ticks(b, at);
            at = closing(b, at + n, n).map_or(at + n, |end| end + n);
            continue;
        }
        if b[at] == b'\\' {
            at += 2;
            continue;
        }
        if b[at..].starts_with(delim) {
            let run = b[at..].iter().take_while(|ch| **ch == c).count();
            let closes = !(b[at - 1].is_ascii_whitespace() || c == b'_' && word(b.get(at + run)))
                && (width == 2 || run != 2);
            if closes {
                return Some((mark, width, at + run - width));
            }
            at += run;
            continue;
        }
        at += 1;
    }
    None
}

fn bracket_link(src: &str, i: usize) -> Option<(&str, &str, usize)> {
    let open = if src[i..].starts_with("![") {
        i + 2
    } else if src[i..].starts_with('[') {
        i + 1
    } else {
        return None;
    };
    let mut depth = 1;
    let mut close = None;
    for (n, ch) in src[open..].char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + n);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let rest = src[close + 1..].strip_prefix('(')?;
    let mut depth = 1;
    let end = rest.char_indices().find_map(|(n, ch)| {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(n)
    })?;
    let target = rest[..end].trim();
    let address = target.split_once(char::is_whitespace).map_or(target, |(a, _)| a);
    let address = address.strip_prefix('<').and_then(|a| a.strip_suffix('>')).unwrap_or(address);
    if address.is_empty() {
        return None;
    }
    Some((&src[open..close], address, close + 2 + end + 1))
}

fn ticks(b: &[u8], at: usize) -> usize {
    b[at..].iter().take_while(|c| **c == b'`').count()
}

fn closing(b: &[u8], from: usize, n: usize) -> Option<usize> {
    let mut i = from;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let len = ticks(b, i);
        if len == n {
            return Some(i);
        }
        i += len;
    }
    None
}

/// A space either side of a code span is the writer making room for a backtick at its edge
/// (`` ` `` reads as one), and is not part of the code. Both or neither, per CommonMark.
fn margin(span: &str) -> &str {
    match span.strip_prefix(' ').and_then(|s| s.strip_suffix(' ')) {
        Some(inner) if !inner.trim().is_empty() => inner,
        _ => span,
    }
}

#[cfg(test)]
mod tests {
    use super::markdown;

    /// GitHub and GitLab break the line there, and nobody writes it to read it.
    #[test]
    fn a_br_tag_breaks_the_line_and_code_keeps_it() {
        for tag in ["<br>", "<br/>", "<br />", "<BR>", "<Br/>"] {
            assert_eq!(markdown(&format!("one{tag}two")).text.as_ref(), "one\ntwo", "{tag}");
        }
        assert_eq!(
            markdown("one <br> two").text.as_ref(),
            "one \ntwo",
            "the next line begins with its letter"
        );
        assert_eq!(
            markdown("one<br>\ntwo").text.as_ref(),
            "one\ntwo",
            "a line end after it is the same break"
        );
        assert_eq!(markdown("**one<br>two**").text.as_ref(), "one\ntwo", "inside a mark too");
        let code = markdown("say `<br>` here");
        assert_eq!(code.text.as_ref(), "say <br> here", "code is shown as written");
        for other in ["<brr>", "<br", "a < br > b", "<b>", "<break>"] {
            assert_eq!(markdown(other).text.as_ref(), other, "{other} is no break");
        }
    }

    #[test]
    fn inline_nested_past_any_reason_reads_as_text() {
        let n = 20_000;
        let links = format!("{}x{}", "[".repeat(n), "](u)".repeat(n));
        let marks = format!("{}x{}", "*a ".repeat(n), " a*".repeat(n));
        murdock_core::work::on_smallest_stack(|| {
            let p = super::markdown(&links);
            assert!(p.text.contains('x'));
            assert!(p.text.contains("[[[["), "past the limit it is shown as written");
            assert!(!p.links.is_empty());
            assert!(super::markdown(&marks).text.contains('x'));
            let (mut text, mut out) = (String::new(), super::Prose::default());
            super::spans(&links, &mut text, &mut out, 0);
            assert!(text.contains('x'));
        });
    }

    use super::*;

    fn spans(p: &Prose) -> Vec<&str> {
        p.code.iter().map(|r| &p.text[r.clone()]).collect()
    }

    #[test]
    fn a_pair_of_stars_does_not_close_an_em_and_one_star_does_not_close_a_strong() {
        let p = markdown("**a**");
        assert_eq!((p.text.as_ref(), p.marks.clone()), ("a", vec![(0..1, Mark::Strong)]));
        let p = markdown("*a **b** c*");
        assert_eq!(p.text, "a b c");
        assert!(
            p.marks.contains(&(0..5, Mark::Em)) && p.marks.contains(&(2..3, Mark::Strong)),
            "{:?}",
            p.marks
        );
        let p = markdown("**a *b* c**");
        assert_eq!(p.text, "a b c");
        assert!(
            p.marks.contains(&(0..5, Mark::Strong)) && p.marks.contains(&(2..3, Mark::Em)),
            "{:?}",
            p.marks
        );
    }

    #[test]
    fn a_wide_first_character_is_stepped_over_whole() {
        assert_eq!(markdown("\u{200c}**bold**").text, "\u{200c}bold");
        assert_eq!(markdown("é_x_").text, "é_x_");
    }

    #[test]
    fn an_emphasis_scan_steps_through_wide_characters() {
        assert_eq!(markdown("*\u{200c}").text, "*\u{200c}");
        assert_eq!(markdown("*a\\é*").text, "a\\é");
        assert_eq!(markdown("**é‌x**").text, "é‌x");
    }

    #[test]
    fn task_keys_become_links_except_inside_code() {
        let jira = Tracker { url: "https://acme.atlassian.net/browse/{key}".into() };
        let p = parse("WEB-1 fixes `WEB-2` for WEB-3.").linked(Some(&jira));
        let links: Vec<(&str, &str)> =
            p.links.iter().map(|(r, u)| (&p.text[r.clone()], u.as_ref())).collect();
        assert_eq!(
            links,
            [
                ("WEB-1", "https://acme.atlassian.net/browse/WEB-1"),
                ("WEB-3", "https://acme.atlassian.net/browse/WEB-3")
            ]
        );
        assert!(parse("WEB-1").linked(None).links.is_empty(), "no tracker, no links");
    }

    #[test]
    fn a_key_with_its_own_page_behind_it_reads_as_the_key() {
        const PAGE: &str = "https://acme.example/browse/PAY-34";
        let jira = Tracker { url: "https://other.example/{key}".into() };
        let read = |src: &str, tracker| {
            let p = markdown(src).linked(tracker);
            let links: Vec<_> = p.links.iter().map(|(r, u)| format!("{}>{u}", &p.text[r.clone()])).collect();
            (p.text.to_string(), links)
        };
        let leads = vec![format!("PAY-34>{PAGE}")];
        for tracker in [None, Some(&jira)] {
            for src in [
                format!("PAY-34 ({PAGE}): why"),
                format!("**PAY-34 ({PAGE})**: why"),
                format!("**PAY-34** ({PAGE}): why"),
                format!("PAY-34 (<{PAGE}>): why"),
                format!("PAY-34 ([{PAGE}]({PAGE})): why"),
                format!("[PAY-34]({PAGE}) ({PAGE}): why"),
            ] {
                assert_eq!(read(&src, tracker), ("PAY-34: why".into(), leads.clone()), "{src}");
            }
            for src in [
                format!("`PAY-34` ({PAGE})"),
                format!("`PAY-34 ({PAGE})`"),
                format!("PAY-34 (`{PAGE}`)"),
                "PAY-34 (https://acme.example/browse/PAY-35)".into(),
                format!("[PAY-34](https://elsewhere.example/a) ({PAGE})"),
                format!("PAY-34 ([{PAGE}](https://elsewhere.example/a))"),
                format!("our plan ({PAGE})"),
            ] {
                let (text, _) = read(&src, tracker);
                assert!(text.contains(" (https://") && text.ends_with(')'), "{src}: {text}");
            }
        }
        let p = markdown(&format!("é **PAY-34 ({PAGE}) and** `c` [d](https://d.example)"));
        assert_eq!(p.text, "é PAY-34 and c d");
        let said = |r: &Range<usize>| p.text[r.clone()].to_string();
        assert_eq!(
            (said(&p.marks[0].0), said(&p.code[0]), said(&p.links[1].0)),
            ("PAY-34 and".into(), "c".into(), "d".into())
        );
    }

    proptest::proptest! {
        /// Only the page of the very key goes from what is read, and only that key gains a link by it.
        #[test]
        fn only_the_page_of_a_key_goes(of in proptest::collection::vec(proptest::sample::select(vec![
            ("PAY-34 (https://x.example/PAY-34)", "PAY-34", Some(("PAY-34", "https://x.example/PAY-34"))),
            ("**AB-1  (https://x.example/a/AB-1)**", "AB-1", Some(("AB-1", "https://x.example/a/AB-1"))),
            ("[Fix PAY-34](https://x.example/PAY-34) (https://x.example/PAY-34)", "Fix PAY-34", Some(("Fix PAY-34", "https://x.example/PAY-34"))),
            ("PAY-3 (https://x.example/PAY-34)", "PAY-3 (https://x.example/PAY-34)", Some(("https://x.example/PAY-34", "https://x.example/PAY-34"))),
            ("`PAY-34 (https://x.example/PAY-34)`", "PAY-34 (https://x.example/PAY-34)", None),
            ("(https://x.example/é)", "(https://x.example/é)", Some(("https://x.example/é", "https://x.example/é"))),
            ("PAY-34", "PAY-34", None),
            ("(PAY-34)", "(PAY-34)", None),
            ("*é word*,", "é word,", None),
        ]), 0..7)) {
            let join = |s: Vec<&str>| s.join(" ");
            let p = markdown(&join(of.iter().map(|o| o.0).collect())).linked(None);
            proptest::prop_assert_eq!(p.text.as_ref(), join(of.iter().map(|o| o.1).collect()));
            let links: Vec<_> = p.links.iter().map(|(r, to)| (&p.text[r.clone()], to.as_ref())).collect();
            proptest::prop_assert_eq!(links, of.iter().filter_map(|o| o.2).collect::<Vec<_>>());
        }
    }

    #[test]
    fn web_addresses_are_links_with_no_tracker_and_a_key_inside_one_is_the_address_s() {
        let jira = Tracker { url: "https://acme.atlassian.net/browse/{key}".into() };
        let p = parse("See https://acme.atlassian.net/browse/WEB-9, and `https://x.y` too (WEB-2).")
            .linked(Some(&jira));
        let links: Vec<(&str, &str)> =
            p.links.iter().map(|(r, u)| (&p.text[r.clone()], u.as_ref())).collect();
        assert_eq!(
            links,
            [
                ("https://acme.atlassian.net/browse/WEB-9", "https://acme.atlassian.net/browse/WEB-9"),
                ("WEB-2", "https://acme.atlassian.net/browse/WEB-2"),
            ],
            "the comma stays with the sentence, the code span stays code, and the key in the address is not a second link"
        );
        let p = parse("docs at http://example.org/a_(b) now").linked(None);
        assert_eq!(
            &p.text[p.links[0].0.clone()],
            "http://example.org/a_(b)",
            "a bracket the address opened is its own"
        );
    }

    #[test]
    fn a_code_span_loses_its_backticks_and_keeps_its_place() {
        let p = parse("The tree is `Section::tree`, built once.");
        assert_eq!(p.text, "The tree is Section::tree, built once.");
        assert_eq!(spans(&p), ["Section::tree"]);
        assert_eq!(p.code, vec![12..25]);
    }

    #[test]
    fn several_spans_come_back_in_order() {
        let p = parse("`a.rs` and `b.rs` differ");
        assert_eq!(p.text, "a.rs and b.rs differ");
        assert_eq!(spans(&p), ["a.rs", "b.rs"]);
        assert!(p.code.windows(2).all(|w| w[0].end <= w[1].start), "ordered and disjoint");
    }

    #[test]
    fn backticks_with_nothing_closing_them_are_text() {
        assert_eq!(parse("a ` b").text, "a ` b");
        assert_eq!(parse("``").text, "``");
        assert!(parse("a ` b").code.is_empty());
    }

    #[test]
    fn a_fence_is_left_as_it_was_written() {
        let p = parse("run ```sh\nls\n``` first");
        assert_eq!(p.text, "run ```sh\nls\n``` first", "a block is not an inline span");
        assert!(p.code.is_empty());
    }

    #[test]
    fn a_doubled_run_lets_a_backtick_inside_the_span() {
        let p = parse("write ``a `b` c`` here");
        assert_eq!(p.text, "write a `b` c here");
        assert_eq!(spans(&p), ["a `b` c"]);
    }

    #[test]
    fn one_space_either_side_makes_room_for_a_backtick_and_is_not_code() {
        let p = parse("the ` `` ` operator");
        assert_eq!(p.text, "the `` operator");
        assert_eq!(spans(&p), ["``"]);
        assert_eq!(parse("a `   ` b").text, "a     b");
    }

    #[test]
    fn prose_without_markup_is_left_alone() {
        let p = parse("Nothing to see here.");
        assert_eq!(p.text, "Nothing to see here.");
        assert!(p.code.is_empty());
        assert_eq!(p, Prose::plain("Nothing to see here."));
    }

    #[test]
    fn a_span_can_hold_more_than_ascii() {
        let p = parse("push `naïve → ok` through");
        assert_eq!(spans(&p), ["naïve → ok"]);
        for r in &p.code {
            assert!(p.text.is_char_boundary(r.start) && p.text.is_char_boundary(r.end));
        }
    }

    #[test]
    fn a_long_line_is_cut_and_its_spans_with_it() {
        assert_eq!(parse("a `b` c").with_long_lines_cut(), None);
        let long = format!("`one` {}`far`\nthen `two`", "é".repeat(20_000));
        let cut = parse(&long).with_long_lines_cut().unwrap();
        assert_eq!(spans(&cut), ["one", "two"]);
        let (first, rest) = cut.text.split_once('\n').unwrap();
        assert!(first.starts_with("one é") && first.ends_with("é\u{2026}"));
        assert_eq!((first.chars().count(), rest), (10_001, "then two"));
    }
}
