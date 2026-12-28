/// What the text is made into, and from what.
#[derive(Clone, Copy, PartialEq)]
enum As {
    Text,
    Markdown,
    /// Markdown of a whole page somebody wrote (`page_to_markdown`).
    Page,
}

pub fn html_to_text(html: &str) -> String {
    convert(html, As::Text)
}

/// A page somebody wrote, as Markdown. Its looks are gone, and they often set apart what its text does not:
/// an element right after another gets a space, outside code. A table of headings alone, which a script
/// fills, is left out.
pub fn page_to_markdown(html: &str) -> String {
    convert(html, As::Page)
}

pub fn blank_line_before_lists(md: &str) -> String {
    let item = |l: &str| {
        let l = l.trim_start_matches(' ');
        l.starts_with("- ")
            || l.starts_with("* ")
            || l.starts_with("+ ")
            || l.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    let mut out = String::with_capacity(md.len() + 8);
    let mut fence = false;
    let mut prev: Option<&str> = None;
    for line in md.split_inclusive('\n') {
        let text = line.trim_end_matches(['\n', '\r']);
        if text.trim_start().starts_with("```") || text.trim_start().starts_with("~~~") {
            fence = !fence;
        }
        if !fence
            && item(text)
            && !text.starts_with(' ')
            && let Some(p) = prev
            && !p.trim().is_empty()
            && !item(p)
            && !p.starts_with(' ')
        {
            out.push('\n');
        }
        out.push_str(line);
        prev = Some(text);
    }
    out
}

enum List {
    Bulleted,
    Numbered { next: usize },
}

pub fn html_to_markdown(html: &str) -> String {
    convert(html, As::Markdown)
}

fn convert(html: &str, into: As) -> String {
    let md = into != As::Text;
    // Right after the end of an element, and inside how many elements of code.
    let (mut after, mut code) = (false, 0usize);
    // Emphasis opened and not written yet: it goes right before its first word.
    let mut marks: Vec<&'static str> = Vec::new();
    let mut out = String::with_capacity(html.len());
    let mut link: Option<(usize, String)> = None;
    let mut pre = 0usize;
    let mut lists: Vec<List> = Vec::new();
    let mut table: Option<Table> = None;
    for piece in pieces(html) {
        let tag = match piece {
            Piece::Text(_) if table.as_ref().is_some_and(|t| t.cell.is_none()) => continue,
            Piece::Text(text) => {
                push_text(&mut out, &mut marks, text, pre > 0);
                after = false;
                continue;
            }
            Piece::Tag(tag) => tag,
        };
        let closing = tag.starts_with('/');
        let name = tag_name(tag).to_ascii_lowercase();
        if into == As::Page {
            let joined = matches!(name.as_str(), "sup" | "sub" | "wbr");
            if after && !closing && !joined && code == 0 {
                push_text(&mut out, &mut marks, " ", false);
            }
            after = closing && !joined;
            if matches!(name.as_str(), "code" | "pre") {
                code = if closing { code.saturating_sub(1) } else { code + 1 };
            }
        }
        if md && table_tag(&name, closing, into, &mut table, &mut out) {
            continue;
        }
        match name.as_str() {
            "br" if table.as_ref().is_some_and(|t| t.cell.is_some()) => out.push(' '),
            "br" => break_line(&mut out, 1),
            "pre" if !closing => {
                write_marks(&mut out, &mut marks);
                break_line(&mut out, 2);
                out.push_str("```\n");
                pre += 1;
            }
            "pre" => {
                pre = pre.saturating_sub(1);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("```");
                break_line(&mut out, 2);
            }
            "ul" | "ol" if md => {
                match closing {
                    true => _ = lists.pop(),
                    false => lists.push(match tag_name(tag).eq_ignore_ascii_case("ol") {
                        true => List::Numbered { next: 1 },
                        false => List::Bulleted,
                    }),
                }
                break_line(&mut out, if lists.is_empty() { 2 } else { 1 });
            }
            name @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") if md => {
                break_line(&mut out, 2);
                if !closing {
                    let level = name[1..].parse().unwrap_or(1);
                    out.push_str(&"#".repeat(level));
                    out.push(' ');
                }
            }
            "strong" | "b" if md => emphasis(&mut out, "**", closing, &mut marks),
            "em" | "i" if md => emphasis(&mut out, "*", closing, &mut marks),
            "del" | "s" | "strike" if md => emphasis(&mut out, "~~", closing, &mut marks),
            "input"
                if md
                    && !closing
                    && attr(tag, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) =>
            {
                let done =
                    tag.split_whitespace().any(|w| w.trim_end_matches('/').eq_ignore_ascii_case("checked"));
                write_marks(&mut out, &mut marks);
                out.push_str(if done { "[x] " } else { "[ ] " });
            }
            "li" if md => {
                break_line(&mut out, 1);
                if !closing {
                    out.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                    match lists.last_mut() {
                        Some(List::Numbered { next }) => {
                            out.push_str(&format!("{next}. "));
                            *next += 1;
                        }
                        _ => out.push_str("- "),
                    }
                }
            }
            "p" | "div" | "blockquote" | "table" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "address" | "article" | "aside" | "dd" | "details" | "dl" | "dt" | "fieldset"
            | "figcaption" | "figure" | "footer" | "form" | "header" | "hr" | "main" | "nav" | "section"
            | "summary" => {
                if !at_marker(&out) {
                    break_line(&mut out, if lists.is_empty() { 2 } else { 1 });
                }
            }
            "li" | "tr" => {
                break_line(&mut out, 1);
                if !closing {
                    out.push_str("- ");
                }
            }
            "img" if !closing && attr(tag, "src").is_some_and(|s| s.contains("/images/")) => {
                let src = decode(attr(tag, "src").unwrap_or_default());
                let alt = attr(tag, "alt").map(decode).unwrap_or_default();
                write_marks(&mut out, &mut marks);
                out.push_str(&format!("![{alt}]({src})"));
            }
            "img" if !closing => {
                if let Some(alt) = attr(tag, "alt") {
                    push_text(&mut out, &mut marks, alt, false);
                }
            }
            "code" if pre == 0 => {
                write_marks(&mut out, &mut marks);
                out.push('`');
            }
            "a" if !closing => link = Some((out.len(), decode(attr(tag, "href").unwrap_or_default()))),
            "a" => {
                if let Some((from, href)) = link.take()
                    // Not there where the cell it began in has ended.
                    && let Some(words) = out.get(from..)
                    && worth_saying(&href, words)
                {
                    out.push_str(" (");
                    out.push_str(&href);
                    out.push(')');
                }
            }
            _ => {}
        }
    }
    out.trim().to_string()
}

/// `mark` around words, and nothing where there are none: an icon is often an empty `<i>`.
fn emphasis(out: &mut String, mark: &'static str, closing: bool, marks: &mut Vec<&'static str>) {
    match marks.iter().rposition(|m| *m == mark) {
        _ if !closing => marks.push(mark),
        Some(empty) => _ = marks.remove(empty),
        None => out.push_str(mark),
    }
}

fn write_marks(out: &mut String, marks: &mut Vec<&'static str>) {
    marks.drain(..).for_each(|mark| out.push_str(mark));
}

struct Table {
    /// Whether a cell holds more than a heading.
    filled: bool,
    rows: Vec<Vec<String>>,
    align: Vec<&'static str>,
    cell: Option<usize>,
}

impl Table {
    /// The cell that ends here. HTML may leave its end tag out: the next cell, row or the end of the table does.
    fn end_cell(&mut self, out: &mut String) {
        let Some(from) = self.cell.take().map(|from| out.floor_char_boundary(from)) else { return };
        let text = out[from..].split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|");
        out.truncate(from);
        if self.rows.is_empty() {
            self.rows.push(Vec::new());
        }
        if let Some(row) = self.rows.last_mut() {
            row.push(text);
        }
    }

    fn write(&self, into: As, out: &mut String) {
        let rows: Vec<_> = self.rows.iter().filter(|r| !r.is_empty()).collect();
        let n = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let waits_for_a_script = !self.filled && rows.len() < 2;
        if n == 0 || (into == As::Page && waits_for_a_script) {
            return;
        }
        let line = |row: &&Vec<String>| {
            let cells: Vec<&str> = (0..n).map(|i| row.get(i).map_or("", String::as_str)).collect();
            format!("| {} |", cells.join(" | "))
        };
        let sep: Vec<&str> = (0..n).map(|i| self.align.get(i).copied().unwrap_or("---")).collect();
        let mut lines = vec![line(&rows[0]), format!("| {} |", sep.join(" | "))];
        lines.extend(rows.iter().skip(1).map(line));
        out.push_str(&lines.join("\n"));
    }
}

fn table_tag(name: &str, closing: bool, into: As, table: &mut Option<Table>, out: &mut String) -> bool {
    match (name, closing) {
        ("table", false) => {
            // A table with another in it only lays things out: what it has so far is read in front of that one,
            // and the rest after it.
            if let Some(mut around) = table.take() {
                let words = around.cell.take().map(|from| out.split_off(out.floor_char_boundary(from)));
                around.write(into, out);
                break_line(out, 2);
                out.push_str(&words.unwrap_or_default());
            }
            break_line(out, 2);
            *table = Some(Table { filled: false, rows: Vec::new(), align: Vec::new(), cell: None });
        }
        ("table", true) => {
            let Some(mut t) = table.take() else { return true };
            t.end_cell(out);
            t.write(into, out);
            break_line(out, 2);
        }
        ("tr", false) => {
            if let Some(t) = table {
                t.end_cell(out);
                t.rows.push(Vec::new());
            }
        }
        ("td" | "th", false) => {
            if let Some(t) = table {
                t.end_cell(out);
                t.cell = Some(out.len());
                t.filled |= name == "td";
            }
        }
        ("td" | "th" | "tr" | "thead" | "tbody" | "tfoot", _) if table.is_some() => {
            if let Some(t) = table {
                t.end_cell(out);
            }
        }
        ("td" | "th", true) => {}
        ("colgroup" | "col", _) if table.is_some() => {}
        ("p" | "div", _) if table.as_ref().is_some_and(|t| t.cell.is_some()) => out.push(' '),
        _ => return false,
    }
    true
}

pub fn anchors(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut open: Option<(String, String)> = None;
    for piece in pieces(html) {
        match piece {
            Piece::Text(text) => {
                if let Some((words, _)) = &mut open {
                    words.push_str(&decode(text));
                }
            }
            Piece::Tag(tag) => match tag_name(tag).to_ascii_lowercase().as_str() {
                "a" if !tag.starts_with('/') => {
                    open = Some((String::new(), decode(attr(tag, "href").unwrap_or_default())));
                }
                "a" => out.extend(open.take()),
                _ => {}
            },
        }
    }
    out
}

enum Piece<'a> {
    Text(&'a str),
    Tag(&'a str),
}

fn pieces(html: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        if open > 0 {
            out.push(Piece::Text(&rest[..open]));
        }
        let after = &rest[open + 1..];
        match tag_end(after) {
            Some(end) => {
                out.push(Piece::Tag(&after[..end]));
                rest = &after[end + 1..];
            }
            None => {
                out.push(Piece::Text(&rest[open..]));
                return out;
            }
        }
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    out
}

fn tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

fn tag_name(tag: &str) -> &str {
    let name = tag.trim_start_matches('/').trim_start();
    let end = name.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(name.len());
    &name[..end]
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(at) = tag[from..].find(name).map(|i| from + i) {
        from = at + name.len();
        let own = tag[..at].chars().next_back().is_none_or(char::is_whitespace);
        if own && let Some(value) = tag[from..].trim_start().strip_prefix('=') {
            let value = value.trim_start();
            let quote = value.chars().next()?;
            if quote == '"' || quote == '\'' {
                return value[1..].find(quote).map(|end| &value[1..1 + end]);
            }
        }
    }
    None
}

fn at_marker(out: &str) -> bool {
    let line = out.rsplit('\n').next().unwrap_or("").trim_start();
    let line = line.strip_suffix("[ ] ").or_else(|| line.strip_suffix("[x] ")).unwrap_or(line);
    line == "- "
        || line.strip_suffix(". ").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn break_line(out: &mut String, n: usize) {
    while out.ends_with(' ') {
        out.pop();
    }
    if out.is_empty() {
        return;
    }
    let have = out.chars().rev().take_while(|c| *c == '\n').count();
    for _ in have..n {
        out.push('\n');
    }
}

fn push_text(out: &mut String, marks: &mut Vec<&'static str>, text: &str, verbatim: bool) {
    let text = decode(text);
    let mut words = text.as_str();
    if !marks.is_empty() && !words.trim().is_empty() {
        if !verbatim && words.starts_with(char::is_whitespace) {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            words = words.trim_start();
        }
        write_marks(out, marks);
    }
    if verbatim {
        out.push_str(words);
        return;
    }
    for c in words.chars() {
        match c.is_whitespace() {
            true if !out.is_empty() && !out.ends_with([' ', '\n']) => out.push(' '),
            true => {}
            false => out.push(c),
        }
    }
}

fn worth_saying(href: &str, words: &str) -> bool {
    if href.is_empty() || words.contains(href) {
        return false;
    }
    let Some((scheme, rest)) = href.split_once(':').filter(|(s, _)| !s.contains('/')) else {
        return false;
    };
    !(scheme.eq_ignore_ascii_case("mailto") && words.contains(rest.trim_start_matches("//")))
}

const LONGEST_ENTITY: usize = 10;

fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match after
            .find(';')
            .filter(|end| *end <= LONGEST_ENTITY)
            .and_then(|end| Some((crate::text::entity(&after[..end])?, end)))
        {
            Some((c, end)) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_list_straight_under_text_gets_its_blank_line() {
        use super::blank_line_before_lists;
        assert_eq!(blank_line_before_lists("Intro:\n- a\n- b"), "Intro:\n\n- a\n- b");
        assert_eq!(blank_line_before_lists("Intro:\r\n1. a\r\n2. b"), "Intro:\r\n\n1. a\r\n2. b");
        let fine = "Intro\n\n- a\n- b\n  wrapped\n- c\n\n```\nx\n- not a list\n```";
        assert_eq!(blank_line_before_lists(fine), fine, "already apart, a continuation, a fence: untouched");
        assert_eq!(blank_line_before_lists("- a\n- b"), "- a\n- b");
    }

    #[test]
    fn a_rendered_table_reads_back_as_a_markdown_table() {
        let html = "<p>Limits:</p>\n<table>\n<thead>\n<tr>\n<th>Plan</th>\n<th>Limit</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td><code>free</code></td>\n<td>60/min</td>\n</tr>\n<tr>\n<td>a | b</td>\n<td></td>\n</tr>\n</tbody>\n</table>\n<p>After.</p>";
        assert_eq!(
            super::html_to_markdown(html),
            "Limits:\n\n| Plan | Limit |\n| --- | --- |\n| `free` | 60/min |\n| a \\| b |  |\n\nAfter."
        );
    }

    use super::*;

    #[test]
    fn a_description_keeps_its_headings_lists_and_boxes() {
        let html = "<h2 id=\"markdown-header-testing\">Testing</h2>\
            <p>Adds <strong>one</strong> status, <em>quietly</em>.</p>\
            <ol><li>first</li><li><p>second</p><ul><li>under it</li></ul></li></ol>\
            <ul><li><input type=\"checkbox\" checked disabled> done</li><li><input type=\"checkbox\"> open</li></ul>";
        assert_eq!(
            html_to_markdown(html),
            "## Testing\n\nAdds **one** status, *quietly*.\n\n1. first\n2. second\n  - under it\n\n- [x] done\n- [ ] open"
        );
        assert_eq!(html_to_text("<h2>Testing</h2><p>x</p>"), "Testing\n\nx", "a comment stays plain text");
    }

    #[test]
    fn a_mention_is_the_name_and_an_emoji_is_the_emoji() {
        let html = r#"<p><span class="ap-mention" data-atlassian-id="712020:00000000-0000-4000-8000-000000000001">@Grace Hopper</span> that works. could the list start with the newest invoice?</p>"#;
        assert_eq!(
            html_to_text(html),
            "@Grace Hopper that works. could the list start with the newest invoice?"
        );
        let smile = r#"<p><span class="ap-mention ap-mention-me" data-atlassian-id="712020:00000000">@Ada Byron</span> useful <img class="emoji" src="https://cdn/1f604.png" alt="😄" title=":smile:" data-emoji-short-name=":smile:" /> </p>"#;
        assert_eq!(html_to_text(smile), "@Ada Byron useful 😄");
    }

    #[test]
    fn entities_come_back_as_characters_and_code_keeps_its_backticks() {
        assert_eq!(html_to_text("<p>Should this be <code>&gt;=</code>?</p>"), "Should this be `>=`?");
        assert_eq!(
            html_to_text("a &amp; b &lt;c&gt; &quot;d&quot; &#39;e&#39; &#x41;"),
            "a & b <c> \"d\" 'e' A"
        );
        assert_eq!(html_to_text("Tom &amp Jerry & co"), "Tom &amp Jerry & co");
    }

    #[test]
    fn blocks_break_lines_and_a_list_keeps_its_bullets() {
        let html = "<p>One</p>\n<p>Two</p>\n<ul><li>a</li><li>b</li></ul><p>after<br/>break</p>";
        assert_eq!(html_to_text(html), "One\n\nTwo\n\n- a\n- b\n\nafter\nbreak");
    }

    #[test]
    fn a_code_block_keeps_its_own_line_breaks_inside_a_fence() {
        let html = "<p>like this:</p>\n<pre><code>fn main() {\n    ok();\n}\n</code></pre>\n<p>see?</p>";
        assert_eq!(html_to_text(html), "like this:\n\n```\nfn main() {\n    ok();\n}\n```\n\nsee?");
    }

    #[test]
    fn a_link_says_where_it_goes_only_when_its_words_do_not() {
        let bare = r#"<p>see <a href="https://acme.atlassian.net/browse/PAY-56" rel="nofollow">https://acme.atlassian.net/browse/PAY-56</a></p>"#;
        assert_eq!(html_to_text(bare), "see https://acme.atlassian.net/browse/PAY-56");
        let named = r#"<p>see <a href="https://example.com/x">the ticket</a></p>"#;
        assert_eq!(html_to_text(named), "see the ticket (https://example.com/x)");
        assert_eq!(
            anchors(named),
            vec![("the ticket".to_string(), "https://example.com/x".to_string())],
            "and the address is there for a reader that wants it apart from the words"
        );
    }

    #[test]
    fn an_address_the_reader_cannot_use_is_not_said() {
        let trailer = concat!(
            r#"<p>Co-Authored-By: Claude <a href="/acme/murdock/src/ced8491/"#,
            "&#109;&#97;&#105;&#108;&#116;&#111;&#58;&#110;&#111;&#114;&#101;&#112;&#108;&#121;",
            "&#64;&#97;&#110;&#116;&#104;&#114;&#111;&#112;&#105;&#99;&#46;&#99;&#111;&#109;",
            r#"">noreply@anthropic.com</a></p>"#
        );
        assert_eq!(html_to_text(trailer), "Co-Authored-By: Claude noreply@anthropic.com");
        let mail = r#"<p>ask <a href="mailto:ada@example.com">ada@example.com</a></p>"#;
        assert_eq!(html_to_text(mail), "ask ada@example.com");
        let named = r#"<p>ask <a href="mailto:ada@example.com">Ada</a></p>"#;
        assert_eq!(html_to_text(named), "ask Ada (mailto:ada@example.com)");
        let inside = r#"<p>see <a href="/acme/murdock/pull-requests/57">the pull request</a></p>"#;
        assert_eq!(html_to_text(inside), "see the pull request");
    }

    #[test]
    fn markup_it_cannot_make_sense_of_comes_back_as_its_text() {
        assert_eq!(html_to_text("<p>a <b>bold</b> <i>claim</i></p>"), "a bold claim");
        assert_eq!(html_to_text("plain text"), "plain text");
        assert_eq!(html_to_text(""), "");
        assert_eq!(html_to_text("a < b"), "a < b");
        assert_eq!(html_to_text(r#"<p title="a>b">text</p>"#), "text");
    }
}
