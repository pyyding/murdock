use crate::inline::{self, Prose};
use crate::select::{Said, Tie, list_mark};
use gpui::SharedString;
use murdock_core::artifact_files::caption;
use murdock_core::forge::charts::{self, Chart};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        text: Prose,
    },
    Paragraph(Prose),
    Item {
        depth: usize,
        /// What stands left of it, a step each: the digits of the number it is under, none for a plain step.
        under: Vec<usize>,
        marker: Marker,
        text: Prose,
    },
    Quote(Prose),
    Code(Prose),
    /// A fence of Mermaid: a chart, or its text where it is not drawn.
    Diagram(Prose),
    Rule,
    Picture {
        url: String,
        fallback: Prose,
        caption: Option<String>,
        asked: Option<Asked>,
    },
    Table {
        table: Table,
        source: Prose,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub nth: usize,
    pub head: Vec<Prose>,
    pub rows: Vec<Vec<Prose>>,
    pub raw: Vec<Vec<String>>,
    pub align: Vec<Align>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Table {
    pub fn columns(&self) -> usize {
        self.raw.iter().map(Vec::len).max().unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    /// As it is written, and how many digits the widest of its list has.
    Number(String, usize),
    Task {
        done: bool,
    },
}

impl Marker {
    pub fn says(&self) -> String {
        match self {
            Marker::Bullet => "•".into(),
            Marker::Number(n, _) => n.clone(),
            Marker::Task { done: true } => "☑".into(),
            Marker::Task { done: false } => "☐".into(),
        }
    }

    /// The digits of its list's widest number, and none where it is no number.
    pub fn digits(&self) -> usize {
        match self {
            Marker::Number(_, digits) => *digits,
            Marker::Bullet | Marker::Task { .. } => 0,
        }
    }
}

impl Block {
    fn each_prose(&mut self, mut to: impl FnMut(&mut Prose)) {
        match self {
            Block::Heading { text, .. } | Block::Item { text, .. } => to(text),
            Block::Paragraph(p) | Block::Quote(p) | Block::Code(p) | Block::Diagram(p) => to(p),
            Block::Picture { fallback, .. } => to(fallback),
            Block::Table { table, .. } => {
                table.head.iter_mut().chain(table.rows.iter_mut().flatten()).for_each(to)
            }
            Block::Rule => {}
        }
    }

    pub fn prose(&self) -> Option<&Prose> {
        match self {
            Block::Heading { text, .. } | Block::Item { text, .. } => Some(text),
            Block::Paragraph(p) | Block::Quote(p) | Block::Code(p) | Block::Diagram(p) => Some(p),
            Block::Picture { fallback, .. } => Some(fallback),
            Block::Table { source, .. } => Some(source),
            Block::Rule => None,
        }
    }
}

pub fn said_of(b: &Block, tie: Tie) -> Option<Said> {
    let mark = match b {
        Block::Item { depth, marker, .. } => list_mark(*depth, &marker.says()),
        _ => String::new(),
    };
    let lines = matches!(b, Block::Code(_) | Block::Diagram(_) | Block::Table { .. });
    Some(Said { text: b.prose()?.text.clone(), tie, mark, lines })
}

/// Block `n` of a page, where only the items of a list stand with no gap between them.
pub fn said(blocks: &[Block], n: usize) -> Option<Said> {
    let above = n.checked_sub(1).and_then(|n| blocks.get(n));
    let listed = |b: Option<&Block>| matches!(b, Some(Block::Item { .. }));
    let b = blocks.get(n)?;
    said_of(b, if listed(above) && listed(Some(b)) { Tie::Line } else { Tie::Apart })
}

enum Open<'a> {
    Paragraph(Vec<&'a str>),
    Item { depth: usize, marker: Marker, lines: Vec<&'a str> },
    Quote(Vec<&'a str>),
    Table(Vec<&'a str>),
}

/// How large a picture is asked to be, in pixels. A `Part` is hundredths of the column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Wide(u32),
    High(u32),
    Part(u32),
}

/// What `![a](b){width=120}` asks for. The scanner has said that what is in the braces is the picture's.
fn asked(line: &str) -> Option<Asked> {
    let (key, value) = line.trim().strip_suffix('}')?.rsplit_once('{')?.1.split_once('=')?;
    let number = |value: &str| value.parse::<u32>().ok();
    match (key, value.strip_suffix('%')) {
        ("width", Some(part)) => Some(Asked::Part(number(part)?.min(100))),
        ("width", None) => Some(Asked::Wide(number(value)?)),
        ("height", None) => Some(Asked::High(number(value)?)),
        _ => None,
    }
}

/// Where a link of a file goes.
pub enum Goes {
    AsWritten,
    To(String),
    /// Its words are no link here.
    Nowhere,
}

/// A text with the blocks it is made of, read once when the text arrives: nothing that draws it reads it again.
#[derive(Debug, Clone, Default)]
pub struct Described {
    text: String,
    blocks: std::sync::Arc<Vec<Block>>,
    /// Whether a line of it is drawn in part.
    cut: bool,
}

impl Described {
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn is_cut(&self) -> bool {
        self.cut
    }
}

impl Described {
    /// A text that is no Markdown, as it is written.
    pub fn plain(text: String) -> Self {
        let mut blocks = vec![Block::Code(Prose::plain(text.trim_end().to_string()))];
        let cut = cut_long_lines(&mut blocks);
        Self { text, blocks: blocks.into(), cut }
    }

    /// A file of a repository: its lines are joined as the hosts join them, and its links go where `to` says.
    pub fn of_file(text: &str, to: impl Fn(&str) -> Goes) -> Self {
        let text = unwrapped(text.trim());
        let mut blocks = blocks(&text);
        let relink = |p: &mut Prose| {
            p.links.retain_mut(|(_, target)| match to(target) {
                Goes::AsWritten => true,
                Goes::To(new) => {
                    *target = new.into();
                    true
                }
                Goes::Nowhere => false,
            });
        };
        let cut = cut_long_lines(&mut blocks);
        blocks.iter_mut().for_each(|block| block.each_prose(relink));
        Self { text, blocks: blocks.into(), cut }
    }
}

impl std::ops::Deref for Described {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl From<String> for Described {
    fn from(text: String) -> Self {
        let blocks = blocks(text.trim()).into();
        Self { text, blocks, cut: false }
    }
}

#[cfg(test)]
thread_local! {
    /// How many texts this thread has read.
    pub static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Leaves of every line of a file what the code view shows of one, and says whether there was more.
pub fn cut_long_lines(blocks: &mut [Block]) -> bool {
    let mut cut = false;
    for block in blocks {
        block.each_prose(|p| {
            if let Some(part) = p.with_long_lines_cut() {
                (*p, cut) = (part, true);
            }
        });
    }
    cut
}

pub fn blocks(src: &str) -> Vec<Block> {
    #[cfg(test)]
    READS.set(READS.get() + 1);
    blocks_with(src, charts::found(src))
}

fn blocks_with(src: &str, charts: Vec<Chart>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut open: Option<Open> = None;
    let mut fence: Option<(String, Vec<&str>)> = None;
    let mut charts = charts.into_iter().peekable();
    let mut lines = src.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        // One reading of what is a chart: what a host is not sent is what is drawn here.
        let end = offset(src, line) + line.len();
        if let Some(chart) = charts.next_if(|c| c.whole.start <= end) {
            if let Some((_, lines)) = fence.take() {
                out.push(fenced(&lines));
            }
            close(open.take(), &mut out);
            while lines.next_if(|l| offset(src, l) < chart.whole.end).is_some() {}
            out.push(Block::Diagram(Prose::plain(chart.source)));
            continue;
        }
        if let Some((delim, lines)) = &mut fence {
            if closes(delim, trimmed) {
                out.push(fenced(lines));
                fence = None;
            } else {
                lines.push(line);
            }
            continue;
        }
        if let Some(delim) = fence_open(trimmed) {
            close(open.take(), &mut out);
            fence = Some((delim, Vec::new()));
            continue;
        }
        // Bitbucket's editor ends a description with a line holding only a zero-width
        // non-joiner; it is as empty as it looks.
        if trimmed.trim_matches('\u{200c}').is_empty() {
            close(open.take(), &mut out);
            continue;
        }
        if let Some((alt, url)) = picture_line(trimmed) {
            close(open.take(), &mut out);
            // The emphasised line joined under it is its caption, not a paragraph of its own.
            let under = lines.peek().map(|l| l.trim()).filter(|n| caption::is_caption_line(trimmed, n));
            let caption = match under {
                Some(n) => {
                    let both = format!("{trimmed}\n{n}");
                    lines.next();
                    caption::of_chunk(&both)
                }
                None => caption::of_chunk(trimmed),
            };
            out.push(picture_of(alt, url, caption, asked(trimmed)));
            continue;
        }
        if let Some(Open::Paragraph(lines)) = &mut open
            && let Some(level) = setext(trimmed)
        {
            let text = inline::markdown(&lines.join(" "));
            open = None;
            out.push(Block::Heading { level, text });
            continue;
        }
        if is_rule(trimmed) {
            close(open.take(), &mut out);
            out.push(Block::Rule);
        } else if let Some((level, text)) = atx(trimmed) {
            close(open.take(), &mut out);
            out.push(Block::Heading { level, text: inline::markdown(text) });
        } else if let Some((marker, text)) = item(trimmed) {
            close(open.take(), &mut out);
            open = Some(Open::Item { depth: depth(line), marker, lines: vec![text] });
        } else if let Some(rest) = quote(trimmed) {
            match &mut open {
                Some(Open::Quote(lines)) => lines.push(rest),
                _ => {
                    close(open.take(), &mut out);
                    open = Some(Open::Quote(vec![rest]));
                }
            }
        } else if trimmed.starts_with('|') {
            match &mut open {
                Some(Open::Table(lines)) => lines.push(trimmed),
                _ => {
                    close(open.take(), &mut out);
                    open = Some(Open::Table(vec![trimmed]));
                }
            }
        } else {
            match &mut open {
                Some(Open::Paragraph(lines) | Open::Item { lines, .. } | Open::Quote(lines)) => {
                    lines.push(trimmed)
                }
                _ => {
                    close(open.take(), &mut out);
                    open = Some(Open::Paragraph(vec![trimmed]));
                }
            }
        }
    }
    close(open, &mut out);
    if let Some((_, lines)) = fence {
        out.push(fenced(&lines));
    }
    widen_numbers(&mut out);
    hang(&mut out);
    out
}

/// Gives each number the digits of the widest in its list, so that the text of all its items starts at one line.
fn widen_numbers<'a>(blocks: impl IntoIterator<Item = &'a mut Block>) {
    struct List<'a> {
        depth: usize,
        last: Option<u64>,
        /// A block that is no item came after the last: only the number after it still belongs to the list.
        parted: bool,
        digits: Vec<&'a mut usize>,
    }
    let end = |list: List| {
        let widest = list.digits.iter().map(|n| **n).max().unwrap_or(0);
        list.digits.into_iter().for_each(|n| *n = widest);
    };
    // The lists that may go on, the outermost first.
    let mut open: Vec<List> = Vec::new();
    for b in blocks {
        let Block::Item { depth, marker, .. } = b else {
            open.iter_mut().for_each(|list| list.parted = true);
            continue;
        };
        while let Some(list) = open.pop_if(|list| list.depth > *depth) {
            end(list);
        }
        let Marker::Number(says, digits) = marker else { continue };
        let number = says[..*digits].parse::<u64>().ok();
        let goes_on = |list: &List| !list.parted || number.is_some_and(|n| n.checked_sub(1) == list.last);
        if let Some(list) = open.pop_if(|list| list.depth == *depth && !goes_on(list)) {
            end(list);
        }
        match open.last_mut().filter(|list| list.depth == *depth) {
            Some(list) => {
                (list.last, list.parted) = (number, false);
                list.digits.push(digits);
            }
            None => open.push(List { depth: *depth, last: number, parted: false, digits: vec![digits] }),
        }
    }
    open.into_iter().for_each(end);
}

/// Has each item begin where the text of the number it is under begins, however deep it was written.
fn hang<'a>(blocks: impl IntoIterator<Item = &'a mut Block>) {
    // The items the next may be under, with what stands left of the text of each.
    let mut above: Vec<(usize, Vec<usize>, bool)> = Vec::new();
    for b in blocks {
        let Block::Item { depth, under, marker, .. } = b else { continue };
        above.retain(|(over, ..)| over < depth);
        *under = match above.last() {
            Some((_, text, true)) => text.clone(),
            Some((over, text, false)) => [&text[..], &vec![0; *depth - over - 1]].concat(),
            None => vec![0; *depth],
        };
        let text = [&under[..], &[marker.digits()]].concat();
        above.push((*depth, text, marker.digits() > 0));
    }
}

/// The text with each paragraph on one line. A file breaks its lines where they get long, and that is no line break in
/// what it says, as it is in a comment. Two spaces or a backslash at the end of a line are one.
fn unwrapped(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut fence: Option<String> = None;
    // Whether the next line goes on from the last, and whether that was a quote.
    let mut goes_on = None;
    let mut table = false;
    let mut lines = src.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        // A table may leave its outer bars out, and is known by the line under its head.
        table = fence.is_none()
            && !trimmed.is_empty()
            && (table || lines.peek().is_some_and(|under| heads_table(trimmed, under)));
        let other = begins_block(trimmed) || item(trimmed).is_some() || quote(trimmed).is_some();
        let row = !trimmed.starts_with('|') && table_row(trimmed).len() > 1;
        let barred = (table && row && !other).then(|| format!("| {trimmed}"));
        table &= barred.is_some() || trimmed.starts_with('|');
        let (line, trimmed) = barred.as_deref().map_or((line, trimmed), |row| (row, row));
        if let Some(delim) = &fence {
            if closes(delim, trimmed) {
                fence = None;
            }
            (out, goes_on) = (out + "\n" + line, None);
            continue;
        }
        fence = fence_open(trimmed);
        let quoted = quote(trimmed);
        let begins = begins_block(trimmed) || trimmed.is_empty() || trimmed.starts_with('|');
        let joins =
            !begins && item(trimmed).is_none() && goes_on.is_some_and(|was: bool| was || quoted.is_none());
        let broken = line.ends_with("  ") || line.ends_with('\\');
        let bare = |says: &str| says.trim_end().trim_end_matches('\\').to_string();
        match (joins, broken) {
            (true, _) => out = out + " " + bare(quoted.unwrap_or(line)).trim(),
            (false, true) => out = out + "\n" + &bare(line),
            (false, false) => out = out + "\n" + line,
        }
        goes_on = (!begins && !broken).then(|| quoted.is_some() || (joins && goes_on == Some(true)));
    }
    out.trim_start_matches('\n').to_string()
}

/// Whether a line is one of its own whatever stands above it. An item and a quote are asked for by themselves.
fn begins_block(line: &str) -> bool {
    fence_open(line).is_some()
        || picture_line(line).is_some()
        || is_rule(line)
        || setext(line).is_some()
        || atx(line).is_some()
}

fn heads_table(head: &str, under: &str) -> bool {
    let cells = table_row(head).len();
    cells > 1 && separator(under).is_some_and(|all| all.len() == cells)
}

pub fn comment(src: &str) -> Vec<(bool, Block)> {
    enum Part {
        Text(String),
        Chart(String),
    }
    let mut parts: Vec<(bool, Part)> = Vec::new();
    let mut fence: Option<String> = None;
    let mut apart = false;
    let mut charts = charts::found(src).into_iter().peekable();
    let mut lines = src.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(chart) = charts.next_if(|c| c.whole.start <= offset(src, line) + line.len()) {
            while lines.next_if(|l| offset(src, l) < chart.whole.end).is_some() {}
            fence = None;
            parts.push((std::mem::take(&mut apart), Part::Chart(chart.source)));
            continue;
        }
        let last = match parts.last_mut() {
            Some((_, Part::Text(part))) => Some(part),
            _ => None,
        };
        if let Some(delim) = &fence {
            if closes(delim, trimmed) {
                fence = None;
            }
            if let Some(part) = last {
                *part += "\n";
                *part += line;
            }
            continue;
        }
        if trimmed.trim_matches('\u{200c}').is_empty() {
            apart = !parts.is_empty();
            continue;
        }
        fence = fence_open(trimmed);
        let last = last.filter(|_| !apart);
        let goes_on = fence.is_none()
            && last.as_ref().is_some_and(|part| {
                let table = trimmed.starts_with('|') && part.starts_with('|');
                let under = line.starts_with([' ', '\t']) && item(part.trim_start()).is_some();
                table || (under && item(trimmed).is_none() && picture_line(trimmed).is_none())
            });
        match last.filter(|_| goes_on) {
            Some(part) => {
                *part += "\n";
                *part += line;
            }
            None => parts.push((std::mem::take(&mut apart), Part::Text(line.to_string()))),
        }
    }
    let read = |(apart, part): (bool, Part)| {
        let blocks = match part {
            Part::Text(text) => with_pictures(&text),
            Part::Chart(source) => vec![Block::Diagram(Prose::plain(source))],
        };
        blocks.into_iter().enumerate().map(move |(n, b)| (apart && n == 0, b))
    };
    let mut out: Vec<(bool, Block)> = parts.into_iter().flat_map(read).collect();
    widen_numbers(out.iter_mut().map(|(_, b)| b));
    hang(out.iter_mut().map(|(_, b)| b));
    out
}

/// Stands for a picture while the words round it are read, so that a mark or a link round both is read whole.
const STAND_IN: char = '\u{e000}';

/// The blocks of one part of a comment, where a picture among words is a block of its own between them. Those in a
/// table stand under it.
fn with_pictures(src: &str) -> Vec<Block> {
    use murdock_core::artifact_files::{Found, films, found, scan};
    let from = src.len() - src.trim_start().len();
    let text = &src[from..];
    if is_upload(text.trim_end()) && found(text.trim_end()) != Some(Found::Neither) {
        return vec![picture_of(UPLOAD, text.trim_end(), None, None)];
    }
    // A picture that leads to a recording is its first frame: the recording stands in its place.
    let plays = |alt: &str, to: &str| films(if is_upload(to) { alt } else { "" }, to);
    let drawn = |s: &scan::Shown| {
        let url = s.target(text);
        url.starts_with("http") || url.starts_with("file://")
    };
    let shown: Vec<_> = scan::scan_drawn(text).into_iter().filter(drawn).collect();
    if shown.iter().all(|s| s.alone && s.syntax != scan::Syntax::Video)
        || fence_open(text).is_some()
        || src.contains(STAND_IN)
    {
        return blocks_with(src, Vec::new());
    }
    let picture = |s: &scan::Shown| {
        let caption = caption::of_chunk(&text[s.whole.clone()]);
        (s.alt(text), s.target(text), picture_of(s.alt(text), s.target(text), caption, None))
    };
    let mut pictures = shown.iter().map(picture);
    if text.starts_with('|') {
        let leads = |s: &scan::Shown| {
            let before = text[..s.whole.start].strip_suffix('[')?;
            let after = text[s.whole.end..].lines().next()?;
            let link = inline::markdown(&format!("[{STAND_IN}{after}"));
            let to = link.links.first().filter(|(r, _)| r.start == 0).map(|(_, to)| to.to_string());
            to.filter(|_| !before.ends_with('\\'))
        };
        let shown =
            shown.iter().zip(pictures).map(|(s, (alt, _, b))| match leads(s).filter(|to| plays(alt, to)) {
                Some(to) => picture_of(alt, &to, None, None),
                None => b,
            });
        return blocks_with(src, Vec::new()).into_iter().chain(shown).collect();
    }
    let mut read = src.to_string();
    for s in shown.iter().rev() {
        // An item that is only its mark is one all the same with this after it.
        read.replace_range(from + s.whole.start..from + s.whole.end, STAND_IN.encode_utf8(&mut [0; 4]));
    }
    let mut out = Vec::new();
    for b in blocks_with(&read, Vec::new()) {
        let Some(p) = b.prose().filter(|p| p.text.contains(STAND_IN)).cloned() else {
            out.push(b);
            continue;
        };
        let mut at = 0;
        for (n, words) in p.text.split(STAND_IN).enumerate() {
            if n > 0
                && let Some((alt, url, picture)) = pictures.next()
            {
                let own = at - STAND_IN.len_utf8()..at;
                let leads = p.links.iter().find(|(r, to)| *r == own && to != url);
                let film = leads.filter(|(_, to)| plays(alt, to));
                out.push(film.map_or(picture, |(_, to)| picture_of(alt, to, None, None)));
                // One that is a link itself: where it leads stands under it.
                let leads = leads.filter(|_| film.is_none());
                out.extend(leads.map(|(_, to)| {
                    let says = SharedString::from(if alt.is_empty() { "link" } else { alt }.to_string());
                    let links = vec![(0..says.len(), to.clone())];
                    Block::Paragraph(Prose { links, ..Prose::plain(says) })
                }));
            }
            out.extend(words_beside(&b, &p, at..at + words.len(), n == 0));
            at += words.len() + STAND_IN.len_utf8();
        }
    }
    out.extend(pictures.map(|(.., b)| b));
    out
}

/// What `at` of `p`, the text of `b`, is beside a picture in it: more of the same block, and nothing where it says
/// nothing. An item keeps its mark whatever it says.
fn words_beside(b: &Block, p: &Prose, at: std::ops::Range<usize>, first: bool) -> Option<Block> {
    let blank = |c: char| c.is_whitespace() || c == '\u{200c}';
    let words = &p.text[at.clone()];
    let start = at.start + words.len() - words.trim_start_matches(blank).len();
    let words = words.trim_matches(blank);
    let empty = words.chars().all(|c| c.is_ascii_punctuation() || blank(c));
    let bytes: Vec<usize> = (start..start + words.len()).collect();
    let text = if empty { Prose::default() } else { p.part(words.to_string(), &bytes) };
    match b {
        Block::Item { depth, under, marker, .. } if first => {
            Some(Block::Item { depth: *depth, under: under.clone(), marker: marker.clone(), text })
        }
        _ if empty => None,
        Block::Heading { level, .. } => Some(Block::Heading { level: *level, text }),
        Block::Quote(_) => Some(Block::Quote(text)),
        _ => Some(Block::Paragraph(text)),
    }
}

fn picture_of(alt: &str, url: &str, caption: Option<String>, asked: Option<Asked>) -> Block {
    let fallback =
        inline::markdown(&format!("![{}]({url})", if alt.is_empty() { unnamed(url) } else { alt }));
    Block::Picture { url: url.to_string(), fallback, caption, asked }
}

/// What a picture or a recording without words is called in a text.
pub fn unnamed(url: &str) -> &'static str {
    if murdock_core::artifact_files::is_recording("", url) { "recording" } else { "picture" }
}

/// An address of GitHub's own uploads. GitHub writes a recording as nothing but its address on a line, and plays it.
pub fn is_upload(line: &str) -> bool {
    let id = line.strip_prefix("https://github.com/user-attachments/assets/");
    id.is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// The words of an upload whose address stands alone, as GitHub writes a recording.
pub const UPLOAD: &str = "recording";

/// The pictures and recordings a comment is drawn with, by their words and addresses, each once.
fn shown_in(src: &str) -> Vec<(String, String)> {
    let lower = src.to_ascii_lowercase();
    if !["![", "<img", "<video", "/user-attachments/assets/"].iter().any(|sign| lower.contains(sign)) {
        return Vec::new();
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for (_, b) in comment(src) {
        let (alt, url) = match b {
            Block::Picture { url, fallback, .. } => (fallback.text.to_string(), url),
            // Its address alone, as it did not come: it may yet.
            Block::Paragraph(p) if is_upload(&p.text) => (UPLOAD.into(), p.text.to_string()),
            _ => continue,
        };
        if out.iter().all(|(_, known)| *known != url) {
            out.push((alt, url));
        }
    }
    out
}

pub fn picture_urls(src: &str) -> Vec<String> {
    shown_in(src).into_iter().map(|(_, url)| url).collect()
}

/// What `comments` show, each once: the pictures, and apart from them what is a recording by its name. Those are
/// large, so no picture waits for one.
pub fn pictures_in(comments: &[murdock_core::forge::Comment]) -> (Vec<String>, Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    let said = comments.iter().filter(|c| !c.deleted);
    let all = said.flat_map(|c| shown_in(c.body.trim())).filter(|(_, url)| seen.insert(url.clone()));
    let (films, pictures): (Vec<_>, Vec<_>) = all.partition(|(alt, url)| is_film(alt, url));
    let urls = |all: Vec<(String, String)>| all.into_iter().map(|(_, url)| url).collect();
    (urls(pictures), urls(films))
}

/// Whether what a comment shows is a recording, as far as is known.
pub fn is_film(alt: &str, url: &str) -> bool {
    use murdock_core::artifact_files::{films, found};
    films(alt, url) || found(url).is_none() && alt == UPLOAD && is_upload(url)
}

/// Beside the link to a picture that could not be read.
pub const UNREAD: &str = "could not be read here";

/// Beside the link to a recording whose file is here and gives no picture.
pub const UNPLAYED: &str = "cannot be played here";

/// The line that stands for a picture that could not be read: its link still opens it.
pub fn unread(fallback: &Prose) -> Prose {
    Prose { text: format!("{} · {UNREAD}", fallback.text).into(), ..fallback.clone() }
}

pub fn toggle_task(src: &str, nth: usize) -> Option<String> {
    let mut seen = 0;
    let mut fence: Option<String> = None;
    let mut at = 0;
    for line in src.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let trimmed = line.trim();
        if let Some(delim) = &fence {
            if closes(delim, trimmed) {
                fence = None;
            }
            continue;
        }
        if let Some(delim) = fence_open(trimmed) {
            fence = Some(delim);
            continue;
        }
        if !matches!(item(trimmed), Some((Marker::Task { .. }, _))) {
            continue;
        }
        if seen < nth {
            seen += 1;
            continue;
        }
        let open = line.find('[')?;
        let mark = start + open + 1;
        let flipped = if src[mark..].starts_with(' ') { "x" } else { " " };
        return Some(format!("{}{flipped}{}", &src[..mark], &src[mark + 1..]));
    }
    None
}

fn close(open: Option<Open>, out: &mut Vec<Block>) {
    let joined = |lines: Vec<&str>| inline::markdown(&lines.join("\n"));
    if let Some(Open::Table(lines)) = &open
        && let Some((raw, align)) = read_table(lines)
    {
        let nth = out.iter().filter(|b| matches!(b, Block::Table { .. })).count();
        let cells = |row: &Vec<String>| row.iter().map(|c| inline::markdown(c)).collect::<Vec<_>>();
        let table = Table {
            nth,
            head: raw.first().map(cells).unwrap_or_default(),
            rows: raw.iter().skip(1).map(cells).collect(),
            raw,
            align,
        };
        out.push(Block::Table { table, source: Prose::plain(lines.join("\n")) });
        return;
    }
    out.push(match open {
        None => return,
        Some(Open::Paragraph(lines)) => Block::Paragraph(joined(lines)),
        Some(Open::Item { depth, marker, lines }) => {
            Block::Item { depth, under: Vec::new(), marker, text: joined(lines) }
        }
        Some(Open::Quote(lines)) => Block::Quote(joined(lines)),
        Some(Open::Table(lines)) => Block::Code(Prose::plain(lines.join("\n"))),
    });
}

pub fn table_row(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = match line.strip_suffix('|') {
        Some(l) if !l.ends_with('\\') => l,
        _ => line,
    };
    let (mut out, mut cell, mut escaped) = (Vec::new(), String::new(), false);
    for c in line.chars() {
        match c {
            '|' if escaped => {
                cell.push('|');
                escaped = false;
            }
            '|' => out.push(std::mem::take(&mut cell).trim().to_string()),
            '\\' if !escaped => escaped = true,
            c => {
                if escaped {
                    cell.push('\\');
                    escaped = false;
                }
                cell.push(c);
            }
        }
    }
    if escaped {
        cell.push('\\');
    }
    out.push(cell.trim().to_string());
    out
}

fn separator(line: &str) -> Option<Vec<Align>> {
    let cells = table_row(line);
    cells
        .iter()
        .map(|c| {
            let c = c.trim();
            let dashes = c.trim_matches(':');
            (!dashes.is_empty() && dashes.chars().all(|x| x == '-')).then(|| {
                match (c.starts_with(':'), c.ends_with(':')) {
                    (true, true) => Align::Center,
                    (false, true) => Align::Right,
                    _ => Align::Left,
                }
            })
        })
        .collect()
}

fn read_table(lines: &[&str]) -> Option<(Vec<Vec<String>>, Vec<Align>)> {
    let align = separator(lines.get(1)?)?;
    let rows: Vec<Vec<String>> =
        lines.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, l)| table_row(l)).collect();
    Some((rows, align))
}

fn table_ranges(src: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    let mut run: Option<(usize, usize, Vec<&str>)> = None;
    let mut at = 0;
    let finish = |run: Option<(usize, usize, Vec<&str>)>, out: &mut Vec<std::ops::Range<usize>>| {
        if let Some((from, to, lines)) = run
            && read_table(&lines).is_some()
        {
            out.push(from..to);
        }
    };
    for line in src.split_inclusive('\n') {
        let (from, to) = (at, at + line.trim_end_matches(['\n', '\r']).len());
        at += line.len();
        let trimmed = line.trim();
        if let Some(delim) = &fence {
            if closes(delim, trimmed) {
                fence = None;
            }
            continue;
        }
        if let Some(delim) = fence_open(trimmed) {
            finish(run.take(), &mut out);
            fence = Some(delim);
            continue;
        }
        if trimmed.starts_with('|') {
            match &mut run {
                Some((_, end, lines)) => {
                    *end = to;
                    lines.push(trimmed);
                }
                None => run = Some((from, to, vec![trimmed])),
            }
        } else {
            finish(run.take(), &mut out);
        }
    }
    finish(run, &mut out);
    out
}

pub fn write_table(raw: &[Vec<String>], align: &[Align]) -> String {
    let n = raw.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let esc = |c: &str| c.replace('|', "\\|").replace('\n', " ");
    let cell = |row: &Vec<String>, i: usize| esc(row.get(i).map(String::as_str).unwrap_or(""));
    let width: Vec<usize> =
        (0..n).map(|i| raw.iter().map(|r| cell(r, i).chars().count()).max().unwrap_or(0).max(3)).collect();
    let line = |row: &Vec<String>| {
        let cells: Vec<String> = (0..n).map(|i| format!("{:w$}", cell(row, i), w = width[i])).collect();
        format!("| {} |", cells.join(" | "))
    };
    let sep: Vec<String> = (0..n)
        .map(|i| {
            let w = width[i];
            match align.get(i).copied().unwrap_or(Align::Left) {
                Align::Left => "-".repeat(w),
                Align::Center => format!(":{}:", "-".repeat(w - 2)),
                Align::Right => format!("{}:", "-".repeat(w - 1)),
            }
        })
        .collect();
    let empty = Vec::new();
    let mut out = vec![line(raw.first().unwrap_or(&empty)), format!("| {} |", sep.join(" | "))];
    out.extend(raw.iter().skip(1).map(line));
    out.join("\n")
}

pub fn edit_table(
    src: &str,
    nth: usize,
    edit: impl FnOnce(&mut Vec<Vec<String>>, &mut Vec<Align>),
) -> Option<String> {
    let range = table_ranges(src).into_iter().nth(nth)?;
    let lines: Vec<&str> = src[range.clone()].lines().map(str::trim).collect();
    let (mut raw, mut align) = read_table(&lines)?;
    edit(&mut raw, &mut align);
    Some(format!("{}{}{}", &src[..range.start], write_table(&raw, &align), &src[range.end..]))
}

pub fn chunks(src: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0;
    let mut fence: Option<String> = None;
    let mut at = 0;
    let mut lines = src.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let (from, mut to) = (at, at + line.trim_end_matches(['\n', '\r']).len());
        at += line.len();
        let trimmed = line.trim();
        if let Some(delim) = &fence {
            if closes(delim, trimmed) {
                fence = None;
            }
            end = to;
            continue;
        }
        if trimmed.trim_matches('\u{200c}').is_empty() {
            if let Some(s) = start.take() {
                out.push(s..end);
            }
            continue;
        }
        if picture_line(trimmed).is_some() {
            if let Some(s) = start.take() {
                out.push(s..end);
            }
            // A caption on the line under the picture goes with it.
            if let Some(next) = lines.next_if(|n| caption::is_caption_line(trimmed, n.trim())) {
                to = at + next.trim_end_matches(['\n', '\r']).len();
                at += next.len();
            }
            out.push(from..to);
            continue;
        }
        if let Some(delim) = fence_open(trimmed) {
            fence = Some(delim);
        }
        start.get_or_insert(from);
        end = to;
    }
    if let Some(s) = start {
        out.push(s..end);
    }
    out
}

pub fn split_pictures(src: &str) -> (String, Vec<(String, String)>) {
    let tidy = |s: &str| s.trim_matches(['\n', '\r']).to_string();
    let mut first = None;
    let mut rest: Vec<(String, String)> = Vec::new();
    let mut from = 0;
    for r in chunks(src) {
        let line = src[r.clone()].trim();
        if picture_line(line).is_none() {
            continue;
        }
        let text = tidy(&src[from..r.start]);
        match rest.last_mut() {
            Some(last) => last.1 = text,
            None => first = Some(text),
        }
        rest.push((line.to_string(), String::new()));
        from = r.end;
    }
    let tail = tidy(&src[from..]);
    match rest.last_mut() {
        Some(last) => last.1 = tail,
        None => first = Some(tail),
    }
    (first.unwrap_or_default(), rest)
}

/// Where a picture dropped at `caret` splits a text part of the description: the words before and
/// after stay as written, less the spaces and line breaks at the cut, which becomes a paragraph
/// break; the next line keeps its indent. A caret inside a word moves to the word's
/// end, and one inside fenced code to the fence's end, so a picture splits neither.
pub fn caret_split(text: &str, caret: usize) -> (&str, &str) {
    let at = caret_at(text, caret);
    let after = text[at..].trim_start_matches([' ', '\t']).trim_start_matches(['\n', '\r']);
    (text[..at].trim_end_matches([' ', '\t', '\n', '\r']), after)
}

/// Where a picture dropped at `caret` goes: there, or the end of the word or the fence it is in.
pub fn caret_at(text: &str, caret: usize) -> usize {
    let mut at = caret.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let inside = |at: usize| {
        text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace())
            && text[at..].chars().next().is_some_and(|c| !c.is_whitespace())
    };
    if inside(at) {
        at += text[at..].find(char::is_whitespace).unwrap_or(text.len() - at);
    }
    let fenced =
        |r: &std::ops::Range<usize>| text[r.clone()].lines().any(|l| fence_open(l.trim_start()).is_some());
    if let Some(r) = chunks(text).into_iter().find(|r| r.start < at && at < r.end && fenced(r)) {
        at = r.end;
    }
    at
}

pub fn join_pictures<'a>(first: &'a str, rest: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut parts = vec![first.trim_matches(['\n', '\r'])];
    for (picture, text) in rest {
        parts.push(picture);
        parts.push(text.trim_matches(['\n', '\r']));
    }
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
}

pub fn block_chunks(src: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, r) in chunks(src).iter().enumerate() {
        out.extend(std::iter::repeat_n(i, blocks(&src[r.clone()]).len()));
    }
    out
}

fn rejoin(src: &str, order: impl IntoIterator<Item = std::ops::Range<usize>>) -> String {
    order.into_iter().map(|r| &src[r]).collect::<Vec<_>>().join("\n\n")
}

/// `src` with `lines` put in as chunks of their own before chunk `at`; at or past the last, after it.
pub fn put_chunks(src: &str, at: usize, lines: &[String]) -> String {
    let all = chunks(src);
    let mut parts: Vec<&str> = all.iter().map(|r| &src[r.clone()]).collect();
    let at = at.min(parts.len());
    for (i, line) in lines.iter().enumerate() {
        parts.insert(at + i, line);
    }
    parts.join("\n\n")
}

pub fn drop_chunk(src: &str, i: usize) -> String {
    rejoin(src, chunks(src).into_iter().enumerate().filter(|(n, _)| *n != i).map(|(_, r)| r))
}

pub fn move_chunk(src: &str, from: usize, to: usize) -> String {
    let mut all = chunks(src);
    if from >= all.len() || to >= all.len() || from == to {
        return src.to_string();
    }
    let moved = all.remove(from);
    all.insert(to, moved);
    rejoin(src, all)
}

pub fn picture_line(line: &str) -> Option<(&str, &str)> {
    use murdock_core::artifact_files::scan::{Syntax, scan};
    let shown = scan(line);
    let [s] = shown.as_slice() else { return None };
    let url = s.target(line);
    let hosted = url.starts_with("http") || url.starts_with("file://");
    // GitHub's sized pictures are `<img>` tags; GitLab's carry `{width=…}`, which the scanner reads.
    (s.alone && matches!(s.syntax, Syntax::Markdown | Syntax::Img) && hosted).then(|| (s.alt(line), url))
}

fn fence_open(line: &str) -> Option<String> {
    let c = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = line.chars().take_while(|x| *x == c).count();
    // With a backtick after them, three are code in a line of words.
    let opens = n >= 3 && (c == '~' || !line[n..].contains('`'));
    opens.then(|| c.to_string().repeat(n))
}

/// Whether `line` ends the block that `delim` opened (`fence_open`).
fn closes(delim: &str, line: &str) -> bool {
    line.starts_with(delim) && line.chars().all(|c| delim.starts_with(c))
}

fn fenced(lines: &[&str]) -> Block {
    Block::Code(Prose::plain(lines.join("\n")))
}

/// Where `line`, a part of `src`, starts in it.
fn offset(src: &str, line: &str) -> usize {
    line.as_ptr() as usize - src.as_ptr() as usize
}

fn is_rule(line: &str) -> bool {
    let Some(c) = line.chars().next().filter(|c| matches!(c, '-' | '*' | '_')) else { return false };
    line.chars().all(|x| x == c || x == ' ') && line.chars().filter(|x| *x == c).count() >= 3
}

fn setext(line: &str) -> Option<u8> {
    let c = line.chars().next()?;
    let level = match c {
        '=' => 1,
        '-' => 2,
        _ => return None,
    };
    line.chars().all(|x| x == c).then_some(level)
}

fn atx(line: &str) -> Option<(u8, &str)> {
    let n = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&n) {
        return None;
    }
    let rest = &line[n..];
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let rest = rest.trim();
    let rest = match rest.trim_end_matches('#') {
        r if r.is_empty() || r.ends_with(' ') => r.trim_end(),
        _ => rest,
    };
    Some((n as u8, rest))
}

fn item(line: &str) -> Option<(Marker, &str)> {
    let (marker, rest) = if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        (Marker::Bullet, rest)
    } else if matches!(line, "-" | "*" | "+") {
        (Marker::Bullet, "")
    } else {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let after = &line[digits..];
        let rest = after.strip_prefix(". ").or_else(|| after.strip_prefix(") "))?;
        (Marker::Number(line[..digits + 1].to_string(), digits), rest)
    };
    let rest = rest.trim_start();
    if let Marker::Bullet = marker {
        for (box_, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
            if let Some(task) = rest.strip_prefix(box_).filter(|t| t.is_empty() || t.starts_with(' ')) {
                return Some((Marker::Task { done }, task.trim_start()));
            }
        }
    }
    Some((marker, rest))
}

fn quote(line: &str) -> Option<&str> {
    line.strip_prefix('>').map(str::trim_start)
}

fn depth(line: &str) -> usize {
    let width: usize =
        line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
    width / 2
}

#[cfg(test)]
mod table_tests {
    use super::*;

    const SRC: &str = "Intro\n\n| Name | Count |\n| --- | ---: |\n| a | 1 |\n| b \\| c | 2 |\n\nAfter";

    #[test]
    fn a_line_break_in_a_paragraph_is_kept() {
        let b = blocks("first line\nsecond `code`\n\n- item\n  more");
        let Block::Paragraph(p) = &b[0] else { panic!() };
        assert_eq!(p.text.as_ref(), "first line\nsecond code");
        let Block::Item { text, .. } = &b[1] else { panic!() };
        assert_eq!(text.text.as_ref(), "item\nmore");
    }

    #[test]
    fn a_table_reads_as_its_cells() {
        let b = blocks(SRC);
        let Some(Block::Table { table, .. }) = b.get(1) else { panic!("{b:?}") };
        assert_eq!(table.nth, 0);
        assert_eq!(table.head.iter().map(|p| p.text.as_ref()).collect::<Vec<_>>(), ["Name", "Count"]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.raw[2], ["b | c", "2"], "an escaped pipe is a pipe in the cell");
        assert_eq!(table.align, [Align::Left, Align::Right]);
        assert!(matches!(b[2], Block::Paragraph(_)));
    }

    /// A break in a cell is drawn as one and kept as the person wrote it: the cell's editor shows
    /// the tag, and writing another cell leaves it alone. A line end typed into a cell is a space
    /// in the source, so it cannot cut the table's row in two.
    #[test]
    fn a_break_in_a_cell_is_drawn_and_stays_as_written() {
        let src = "| Step | What |\n|---|---|\n| one | first<br>then second |\n| two | b |\n";
        let Some(Block::Table { table, .. }) = blocks(src).into_iter().next() else { panic!("a table") };
        assert_eq!(table.rows[0][1].text.as_ref(), "first\nthen second");
        assert_eq!(table.raw[1][1], "first<br>then second", "what the cell's editor opens with");
        let out = edit_table(src, 0, |rows, _| rows[2][1] = "typed\nover two lines".into()).unwrap();
        assert!(out.contains("| first<br>then second |"), "another cell keeps its break: {out}");
        assert!(out.contains("| typed over two lines "), "a typed line end is a space: {out}");
        assert_eq!(out.lines().count(), 4, "and the table has the rows it had: {out}");
    }

    #[test]
    fn lines_of_pipes_without_a_separator_stay_as_typed() {
        assert!(matches!(blocks("| a | b |\n| c | d |")[0], Block::Code(_)));
    }

    #[test]
    fn a_table_is_edited_in_place() {
        let out = edit_table(SRC, 0, |rows, align| {
            for r in rows.iter_mut() {
                r.push(String::new());
            }
            align.push(Align::Left);
            rows[0][2] = "New".into();
            rows.push(vec!["c".into(), "3".into(), "x".into()]);
        })
        .expect("the table is there");
        assert!(out.starts_with("Intro\n\n| Name   | Count | New |\n| ------ | ----: | --- |"), "{out}");
        assert!(out.ends_with("\n\nAfter"), "{out}");
        assert!(out.contains("| b \\| c | 2     |     |"), "{out}");
        let Some(Block::Table { table, .. }) = blocks(&out).into_iter().nth(1) else { panic!() };
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.align, [Align::Left, Align::Right, Align::Left]);
        assert_eq!(edit_table(SRC, 1, |_, _| {}), None);
    }

    #[test]
    fn a_table_in_a_fence_is_not_counted() {
        let src = "```\n| a |\n| - |\n```\n\n| x |\n| - |\n| 1 |";
        let out = edit_table(src, 0, |rows, _| rows[1][0] = "2".into()).expect("the table after the fence");
        assert!(out.starts_with("```\n| a |\n| - |\n```"), "{out}");
        assert!(out.ends_with("| 2   |"), "{out}");
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    #[test]
    fn a_picture_moves_and_goes_as_its_chunk() {
        let src = "Intro.\n\n![](https://x/a.png){: data-width='50' }\n\u{200c}\n\n- one\n- two\n\n```\na\n\nb\n```";
        assert_eq!(chunks(src).len(), 4, "the fence keeps its blank line");
        assert_eq!(block_chunks(src), vec![0, 1, 2, 2, 3]);
        assert_eq!(drop_chunk(src, 1), "Intro.\n\n- one\n- two\n\n```\na\n\nb\n```");
        assert!(move_chunk(src, 1, 2).starts_with("Intro.\n\n- one\n- two\n\n![](https://x/a.png)"));
        assert!(move_chunk(src, 1, 0).starts_with("![](https://x/a.png)"));
    }

    #[test]
    fn a_picture_between_lines_of_words_goes_alone() {
        let src = "Before:\n![](https://x/a.png)\nAfter:\n![](https://x/b.png)";
        assert_eq!(block_chunks(src), vec![0, 1, 2, 3]);
        assert_eq!(drop_chunk(src, 3), "Before:\n\n![](https://x/a.png)\n\nAfter:");
    }

    #[test]
    fn a_line_that_is_a_picture_is_a_picture_and_bitbuckets_width_is_not_text() {
        let src = "Words.\n\n![](https://bitbucket.org/%7B%7D/x/images/1-a.png){: data-width='33.3' data-layout='center' }\n\u{200c}";
        let b = blocks(src);
        assert_eq!(b.len(), 2, "{b:?}");
        assert!(
            matches!(&b[1], Block::Picture { url, .. } if url == "https://bitbucket.org/%7B%7D/x/images/1-a.png")
        );
    }

    #[test]
    fn a_description_cut_at_its_pictures_joins_back_as_it_was() {
        let src =
            "Intro\n\n![a](https://x/1.png){: data-width='50' }\n\nMiddle\nmore\n\n![b](https://x/2.png)";
        let (first, rest) = split_pictures(src);
        assert_eq!(first, "Intro");
        assert_eq!(rest[0], ("![a](https://x/1.png){: data-width='50' }".into(), "Middle\nmore".into()));
        assert_eq!(rest[1], ("![b](https://x/2.png)".into(), String::new()));
        assert_eq!(join_pictures(&first, rest.iter().map(|(p, t)| (p.as_str(), t.as_str()))), src);
        assert_eq!(split_pictures("just words"), ("just words".into(), vec![]));
    }

    #[test]
    fn a_picture_inside_words_stays_words() {
        assert!(matches!(blocks("see ![a](https://x/a.png) here")[0], Block::Paragraph(_)));
    }

    /// What a comment is drawn as: a picture by its name, words as they read.
    fn drawn(src: &str) -> Vec<String> {
        let one = |(_, b): (bool, Block)| match &b {
            Block::Picture { url, .. } => format!("img {}", url.rsplit('/').next().unwrap()),
            Block::Item { marker, text, .. } => format!("{} {}", marker.says(), text.text),
            Block::Quote(p) => format!("> {}", p.text),
            Block::Heading { text, .. } => format!("# {}", text.text),
            b => b.prose().map_or("---".into(), |p| p.text.to_string()),
        };
        comment(src).into_iter().map(one).collect()
    }

    #[test]
    fn a_picture_among_the_words_of_a_comment_stands_between_them() {
        let says: [(&str, &[&str]); 26] = [
            ("See ![a](https://x/a.png) here.", &["See", "img a.png", "here."]),
            ("See ![a](https://x/a.png).", &["See", "img a.png"]),
            (
                "Was ![](https://x/a.png){: data-width='33' } is ![](https://x/b.png)",
                &["Was", "img a.png", "is", "img b.png"],
            ),
            ("![a](https://x/a.png) ![b](https://x/b.png)", &["img a.png", "img b.png"]),
            ("- one ![a](https://x/a.png) two\n- three", &["• one", "img a.png", "two", "• three"]),
            ("1. ![a](https://x/a.png)\n2. b", &["1. ", "img a.png", "2. b"]),
            ("- [x] ![a](https://x/a.png)", &["☑ ", "img a.png"]),
            ("- one\n    - two ![a](https://x/a.png)", &["• one", "• two", "img a.png"]),
            ("> said ![a](https://x/a.png) so", &["> said", "img a.png", "> so"]),
            ("> ![a](https://x/a.png)", &["img a.png"]),
            ("## New ![a](https://x/a.png) look", &["# New", "img a.png", "# look"]),
            ("so <img width=\"9\" src=\"https://x/a.png\"> it is", &["so", "img a.png", "it is"]),
            ("[![a](https://x/a.png)](https://x/page) then", &["img a.png", "a", "then"]),
            ("[![a](https://x/a.png)](https://x/a.png)", &["img a.png"]),
            ("**See ![a](https://x/a.png) here**", &["See", "img a.png", "here"]),
            ("[see ![a](https://x/a.png) now](https://y)", &["see", "img a.png", "now"]),
            ("(![a](https://x/a.png))", &["img a.png"]),
            ("[![a](https://x/a.png)](https://x/a.png \"Large\")", &["img a.png"]),
            ("`![a](https://x/a.png)` is code", &["![a](https://x/a.png) is code"]),
            ("see ![clip.mp4](https://x/clip.mp4) here", &["see", "img clip.mp4", "here"]),
            ("[![the run](https://x/a.png)](https://x/run.mp4) then", &["img run.mp4", "then"]),
            ("[![a.mp4](https://x/a.png)](https://x/page)", &["img a.png", "a.mp4"]),
            ("<video src=\"https://x/run.mp4\" controls></video>", &["img run.mp4"]),
            ("so <video src='https://x/run.webm'></video> it is", &["so", "img run.webm", "it is"]),
            ("https://github.com/user-attachments/assets/0a-1", &["img 0a-1"]),
            (
                "see https://github.com/user-attachments/assets/0a-1",
                &["see https://github.com/user-attachments/assets/0a-1"],
            ),
        ];
        for (src, all) in says {
            assert_eq!(drawn(src), all, "{src}");
        }
        let [_, (_, Block::Paragraph(to))] = &comment("[![a](https://x/a.png)](https://y/Foo_(bar))")[..]
        else {
            panic!("the picture and where it leads")
        };
        assert_eq!(to.links, [(0..1, "https://y/Foo_(bar)".into())]);
        let both = comment("**See ![a](https://x/a.png) here**");
        let marks: Vec<_> = both.iter().filter_map(|(_, b)| b.prose()).map(|p| p.marks.len()).collect();
        assert_eq!(marks, [1, 0, 1], "a mark round the picture is on the words at both its sides");
        let table = drawn("| a |\n|---|\n| ![a](https://x/a.png) |");
        assert_eq!((table.len(), table[1].as_str()), (2, "img a.png"));
        let table = drawn("| a |\n|---|\n| [![a](https://x/a.png)](https://x/run.mp4) |");
        assert_eq!((table.len(), table[1].as_str()), (2, "img run.mp4"));
    }

    proptest::proptest! {
        /// Every picture a host shows in a comment is drawn, once each time and in order, and no word beside it is lost.
        #[test]
        fn a_comment_is_drawn_with_all_its_pictures_and_all_its_words(
            lines in proptest::collection::vec((
                proptest::sample::select(vec!["", "- ", "3. ", "> ", "# ", "- [ ] ", "  - "]),
                proptest::collection::vec(
                    proptest::sample::select(vec![
                        "![one](https://x/1.png)", "![](https://x/2.png){: data-width='5' }", "[![l](https://x/3.png)](https://y/)",
                        "<img src='https://x/4.png'>", "<video src='https://x/8.mp4'></video>", "![run.mp4](https://x/9)", "word", "**bold**", "`![c](https://x/5.png)`", "é", "1. so", ".",
                        "**bold ![](https://x/6.png) word**", "[é ![m](https://x/7.png) so](https://y/)",
                    ]),
                    0..5,
                ),
            ), 0..6)
        ) {
            use murdock_core::artifact_files::scan;
            let src = lines.iter().map(|(mark, of)| format!("{mark}{}", of.join(" "))).collect::<Vec<_>>().join("\n");
            let all = comment(&src);
            let urls: Vec<&str> =
                all.iter().filter_map(|(_, b)| if let Block::Picture { url, .. } = b { Some(&**url) } else { None }).collect();
            let shown = scan::scan_drawn(&src);
            let found: Vec<&str> = shown.iter().map(|s| s.target(&src)).collect();
            proptest::prop_assert_eq!(urls, found, "{:?}", src);
            let read: String = all.iter().filter_map(|(_, b)| b.prose()).map(|p| p.text.to_string() + " ").collect();
            for word in ["word", "bold", "é", "so"] {
                proptest::prop_assert_eq!(read.matches(word).count(), src.matches(word).count(), "{} in {:?}", word, src);
            }
        }
    }

    /// The shared corpus that core and the phone read too: each reader finds the same caption.
    #[test]
    fn every_reader_finds_the_same_caption() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/captions/corpus.json");
        let corpus: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in corpus {
            let text = case["text"].as_str().unwrap();
            let want = case["caption"].as_str().map(str::to_string);
            let got = blocks(text).into_iter().find_map(|b| match b {
                Block::Picture { caption, .. } => Some(caption),
                _ => None,
            });
            assert_eq!(got, Some(want), "{}: {text:?}", case["says"]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inline::Mark;

    fn text(b: &Block) -> &str {
        b.prose().map_or("", |p| p.text.as_ref())
    }

    #[test]
    fn a_picture_says_how_large_it_is_asked_to_be() {
        let of = |line: &str| match &blocks(line)[..] {
            [Block::Picture { asked, .. }] => *asked,
            other => panic!("{other:?}"),
        };
        assert_eq!(of("![a](https://a.b/c.png){width=120}"), Some(Asked::Wide(120)));
        assert_eq!(of("![a](https://a.b/c.png){width=250%}"), Some(Asked::Part(100)));
        assert_eq!(of("![a](https://a.b/c.png){height=40}"), Some(Asked::High(40)));
        assert_eq!(of("![a](https://a.b/c.png){: data-width='50' }"), None);
        assert_eq!(of("![a](https://a.b/c.png)"), None);
    }

    #[test]
    fn a_link_that_leads_nowhere_is_its_words() {
        let page = Described::of_file("- [Usage](#usage) and [a](b)", |link| match link {
            "b" => Goes::AsWritten,
            _ => Goes::Nowhere,
        });
        let Block::Item { text, .. } = &page.blocks()[0] else { panic!("an item") };
        assert_eq!((text.text.as_ref(), text.links.len()), ("Usage and a", 1));
    }

    #[test]
    fn a_readme_of_tags_is_drawn_as_blocks() {
        let src = "<!-- nobody\nreads this -->\n<p align=\"center\">\n  <img src=\"https://a.b/logo.png\" width=120 alt=\"Logo\">\n</p>\n\
                   <h1 align=\"center\">Ledger</h1>\n<p>Books, <b>closed</b>\n<a href=\"docs/a.md\">each month</a>.</p>\n\
                   <details><summary>Run it</summary>\n\n    ledger run <file>\n\n- See [the plans].\n</details>\n\n\
                   [the plans]: docs/plans.md\n";
        let page = Described::of_file(&murdock_core::artifact_files::tags::read(src), |link| {
            Goes::To(format!("here:{link}"))
        });
        let [picture, title, says, summary, code, item] = page.blocks() else {
            panic!("{:#?}", page.blocks())
        };
        assert!(matches!(picture, Block::Picture { asked: Some(Asked::Wide(120)), .. }));
        assert!(matches!(title, Block::Heading { level: 1, text, .. } if text.text == "Ledger"));
        let Block::Paragraph(says) = says else { panic!("{says:?}") };
        assert_eq!(says.text, "Books, closed each month.");
        assert_eq!(says.links[0].1, "here:docs/a.md");
        assert!(matches!(summary, Block::Paragraph(p) if p.text == "Run it"));
        assert!(matches!(code, Block::Code(p) if p.text == "ledger run <file>"));
        assert!(matches!(item, Block::Item { text, .. } if text.links[0].1 == "here:docs/plans.md"));
    }

    #[test]
    fn a_line_that_ends_in_two_spaces_or_a_backslash_is_a_line_of_its_own() {
        let file = |src: &str| {
            let drawn = Described::of_file(src, |_| Goes::AsWritten);
            drawn.blocks().iter().map(|b| text(b).to_string()).collect::<Vec<_>>()
        };
        assert_eq!(
            file("One service and\na queue.\n\n- an item\n  goes on\n"),
            ["One service and a queue.", "an item goes on"]
        );
        assert_eq!(file("Ann  \nBo\\\nCy\nDi"), ["Ann\nBo\nCy Di"]);
        assert_eq!(file("> a\n> b\nc"), ["a b c"]);
        assert_eq!(file("```\na\nb\n```"), ["a\nb"], "code keeps its lines");
    }

    #[test]
    fn a_table_without_its_outer_bars_is_a_table() {
        let drawn = |src: &str| Described::of_file(src, |_| Goes::AsWritten).blocks().to_vec();
        let all = drawn("Such:\na | b\n--- | :--:\n1 | `x`\n2 | y\n\nThe end\nof it | all");
        let [Block::Paragraph(_), Block::Table { table, .. }, Block::Paragraph(end)] = &all[..] else {
            panic!("{all:?}")
        };
        assert_eq!(table.raw, [["a", "b"], ["1", "`x`"], ["2", "y"]]);
        assert_eq!(end.text, "The end of it | all");
        assert!(!drawn("```\na | b\n--- | ---\n```").iter().any(|b| matches!(b, Block::Table { .. })));
        let then = drawn("a | b\n--|--\n1 | 2\n# Next");
        assert!(matches!(&then[..], [Block::Table { .. }, Block::Heading { .. }]), "{then:?}");
    }

    proptest::proptest! {
        /// A file's lines joined change no block: only the line breaks in a text are spaces.
        #[test]
        fn joining_the_lines_of_a_file_changes_no_block(
            lines in proptest::collection::vec(
                proptest::sample::select(vec![
                    "", "words go", "  on here", "- an item", "1. one", "> said", "# Why", "===", "---", "| a | b |",
                    "|---|---|", "```", "~~~", "    deep", "![a](b.png)", "[a](b)", "- [ ] do", "* * *", "**bold**",
                ]),
                0..14,
            )
        ) {
            let src = lines.join("\n").trim().to_string();
            let says = |all: Vec<Block>| -> Vec<(std::mem::Discriminant<Block>, String)> {
                let one = |b: Block| {
                    let code = matches!(b, Block::Code(_) | Block::Diagram(_) | Block::Table { .. });
                    let text = text(&b).to_string();
                    (std::mem::discriminant(&b), if code { text } else { text.replace('\n', " ") })
                };
                all.into_iter().map(one).collect()
            };
            proptest::prop_assert_eq!(says(blocks(&unwrapped(&src))), says(blocks(&src)), "{:?}", src);
        }

        /// What is drawn as a chart is what is taken out of a text on its way to a host that draws none.
        #[test]
        fn the_charts_a_page_draws_are_those_a_host_is_spared(
            lines in proptest::collection::vec(
                proptest::sample::select(vec![
                    "", "```mermaid", "~~~ Mermaid x", "```", "~~~", "````", "```rust", "a --> b", "words",
                    "- ```mermaid", "  ```", "  a", "> ```mermaid", "> a", "> ```", "1. one", "| a |", "# Why",
                    "Diagram: a", "    ```mermaid",
                ]),
                0..12,
            )
        ) {
            let text = lines.join("\n");
            let drawn = |all: Vec<Block>| -> Vec<String> {
                let one = |b| if let Block::Diagram(p) = b { Some(p.text.to_string()) } else { None };
                all.into_iter().filter_map(one).collect()
            };
            let found: Vec<String> =
                charts::found(&text).into_iter().map(|c| c.source).collect();
            proptest::prop_assert_eq!(&drawn(blocks(&text)), &found);
            proptest::prop_assert_eq!(&drawn(comment(&text).into_iter().map(|(_, b)| b).collect()), &found);
        }
    }

    #[test]
    fn a_page_is_copied_with_the_gaps_and_the_markers_it_is_read_with() {
        use crate::select::{Selection, Spot, column};
        let page = blocks("# Why\nIt was slow.\n\n- one\n- two\n\n---\n\n```\na();\n  b();\n```");
        let copy = |from, to| {
            let sel = Selection::all(column::PAGE, from, to);
            sel.text((0..page.len()).filter_map(|n| Some((n.into(), said(&page, n)?))))
        };
        let spot = |block: usize, byte| Spot { at: block.into(), byte };
        let whole = copy(spot(0, 0), spot(5, 11));
        assert_eq!(whole, "Why\n\nIt was slow.\n\n• one\n• two\n\na();\n  b();");
        assert_eq!(copy(spot(2, 0), spot(2, 3)), "one", "an item alone is its words");
        assert_eq!(copy(spot(2, 1), spot(3, 3)), "ne\n• two", "a marker comes with the start of its item");
    }

    #[test]
    fn a_description_reads_as_the_blocks_it_was_written_in() {
        let out = blocks(
            "Adds one status\nand tells the user.\n\n**How it is decided**\n- Browser events.\n- Server reachability\n  over two lines\n\n## Testing\n\n- [ ] Stop the API\n- [x] Go offline\n1. first\n2) second",
        );
        let kinds: Vec<String> = out
            .iter()
            .map(|b| match b {
                Block::Heading { level, .. } => format!("h{level}"),
                Block::Paragraph(_) => "p".into(),
                Block::Item { marker: Marker::Bullet, .. } => "-".into(),
                Block::Item { marker: Marker::Task { done }, .. } => format!("[{done}]"),
                Block::Item { marker: Marker::Number(n, _), .. } => n.clone(),
                Block::Quote(_) => ">".into(),
                Block::Code(_) => "code".into(),
                Block::Diagram(_) => "chart".into(),
                Block::Table { .. } => "table".into(),
                Block::Picture { .. } => "img".into(),
                Block::Rule => "hr".into(),
            })
            .collect();
        assert_eq!(kinds, ["p", "p", "-", "-", "h2", "[false]", "[true]", "1.", "2)"]);
        assert_eq!(
            text(&out[0]),
            "Adds one status\nand tells the user.",
            "a line break is kept, as the host shows it"
        );
        assert_eq!(text(&out[1]), "How it is decided", "the stars are emphasis, not text");
        assert_eq!(text(&out[3]), "Server reachability\nover two lines", "a wrapped item keeps its break");
        assert_eq!(text(&out[5]), "Stop the API");
    }

    #[test]
    fn a_task_and_a_cell_keep_the_address_that_is_not_drawn() {
        const LINE: &str = "PAY-34 (https://acme.example/browse/PAY-34): why";
        let src = format!("- [ ] {LINE}\n\n| a |\n| - |\n| {LINE} |");
        let drawn = blocks(&src);
        assert_eq!(drawn[0].prose().unwrap().text, "PAY-34: why");
        assert_eq!(toggle_task(&src, 0), Some(src.replace("[ ]", "[x]")));
        let same = edit_table(&src, 0, |rows, _| {
            assert_eq!(rows[1][0], LINE);
            rows[1][0].push('!');
        });
        assert_eq!(same.unwrap().matches(LINE).count(), 2);
    }

    #[test]
    fn a_task_box_flips_and_nothing_else_moves() {
        let src = "Intro\n\n- [ ] one\n  - [X] two\n```\n- [ ] in code\n```\n* [ ] three\n";
        assert_eq!(toggle_task(src, 0).unwrap(), src.replacen("- [ ] one", "- [x] one", 1));
        assert_eq!(toggle_task(src, 1).unwrap(), src.replacen("[X] two", "[ ] two", 1));
        assert_eq!(
            toggle_task(src, 2).unwrap(),
            src.replacen("* [ ] three", "* [x] three", 1),
            "fenced code is not a task"
        );
        assert_eq!(toggle_task(src, 3), None);
    }

    #[test]
    fn nesting_comes_from_indentation() {
        let out = blocks("- a\n  - b\n    - c\n- d");
        let depths: Vec<usize> =
            out.iter().map(|b| if let Block::Item { depth, .. } = b { *depth } else { 99 }).collect();
        assert_eq!(depths, [0, 1, 2, 0]);
    }

    #[test]
    fn the_numbers_of_one_list_are_as_wide_as_its_widest() {
        let src = "8. a\n9. b\n   1. in it\n   - and\n10. c\n\n11. d\n\nText\n\n1. another";
        let digits = |b: &Block| if let Block::Item { marker, .. } = b { marker.digits() } else { 9 };
        assert_eq!(blocks(src).iter().map(digits).collect::<Vec<_>>(), [2, 2, 1, 0, 2, 2, 9, 1]);
        assert_eq!(comment(src).iter().map(|(_, b)| digits(b)).collect::<Vec<_>>(), [2, 2, 1, 0, 2, 2, 9, 1]);
        let commands = "8. a\n```\nx\n```\n9. b\n```\ny\n```\n10. c\n\n# Another\n\n1. d";
        assert_eq!(blocks(commands).iter().map(digits).collect::<Vec<_>>(), [2, 9, 2, 9, 2, 9, 1]);
    }

    #[test]
    fn an_item_under_a_number_begins_where_its_text_does() {
        let under = |src: &str| -> Vec<Vec<usize>> {
            let of = |b| if let Block::Item { under, .. } = b { under } else { vec![9] };
            let all: Vec<_> = blocks(src).into_iter().map(of).collect();
            assert_eq!(comment(src).into_iter().map(|(_, b)| of(b)).collect::<Vec<_>>(), all);
            all
        };
        let none = Vec::new;
        assert_eq!(under("9. a\n   - b\n     - c\n10. d"), [none(), vec![2], vec![2, 0], none()]);
        assert_eq!(under("100. a\n     - b\n     1. c\n        - d"), [none(), vec![3], vec![3], vec![3, 1]]);
        assert_eq!(under("- a\n  10. b\n      - c\n  - d"), [none(), vec![0], vec![0, 2], vec![0]]);
        assert_eq!(
            under("- a\n    - b\n- c"),
            [none(), vec![0, 0], none()],
            "under a bullet as it was written"
        );
    }

    #[test]
    fn a_hash_needs_a_space_to_be_a_heading() {
        assert!(matches!(&blocks("#123 is the issue")[0], Block::Paragraph(_)));
        assert!(matches!(&blocks("### Why ###")[0], Block::Heading { level: 3, .. }));
        assert_eq!(text(&blocks("### Why ###")[0]), "Why");
        assert!(matches!(&blocks("Title\n=====")[0], Block::Heading { level: 1, .. }));
        assert!(matches!(&blocks("Title\n---")[0], Block::Heading { level: 2, .. }));
        assert_eq!(blocks("a\n\n---\n\nb")[1], Block::Rule);
    }

    #[test]
    fn no_picture_waits_for_a_recording_and_an_upload_that_did_not_come_is_its_link() {
        let up = "https://github.com/user-attachments/assets/0c-never";
        let says = |body: &str| murdock_core::forge::Comment { body: body.into(), ..Default::default() };
        let all = [says("![](https://h/run.mp4)"), says(up), says("![](https://h/a.png)")];
        let split = (vec!["https://h/a.png".to_string()], vec!["https://h/run.mp4".to_string(), up.into()]);
        assert_eq!(pictures_in(&all), split);
        assert!(matches!(&comment(up)[..], [(_, Block::Picture { .. })]));
        murdock_core::artifact_files::asked_for(&[up.to_string()]);
        assert!(matches!(&comment(up)[..], [(_, Block::Paragraph(p))] if p.text == up));
        assert_eq!(picture_urls(up), [up], "it is asked for again");
    }

    #[test]
    fn a_fence_and_a_table_keep_their_lines() {
        let out = blocks("run:\n```sh\nls -la\n  # **not** a heading\n```\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert_eq!(text(&out[1]), "ls -la\n  # **not** a heading");
        assert_eq!(text(&out[2]), "| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(matches!(out[2], Block::Table { .. }), "a table is read into its cells");
        let open = blocks("```\nnever closed");
        assert_eq!(text(&open[0]), "never closed", "an unclosed fence keeps what it holds");
        let spans = blocks("```npm install```\nThen run it.");
        assert!(matches!(&spans[..], [Block::Paragraph(p)] if p.text.contains("Then run it.")), "{spans:?}");
        assert!(matches!(&blocks("~~~a`b\nx\n~~~")[..], [Block::Code(_)]), "tildes may have one after them");
    }

    #[test]
    fn a_quote_is_its_lines_without_the_marks() {
        let out = blocks("> one\n> two\nthree");
        assert_eq!(out, [Block::Quote(inline::markdown("one\ntwo\nthree"))]);
    }

    #[test]
    fn emphasis_links_and_code_come_out_of_the_text() {
        let p =
            inline::markdown("**Look first at:** `a.ts` (the _wasOpen_ rule), [docs](https://x.y/z \"t\")");
        assert_eq!(p.text, "Look first at: a.ts (the wasOpen rule), docs");
        let marked: Vec<(&str, Mark)> = p.marks.iter().map(|(r, m)| (&p.text[r.clone()], *m)).collect();
        assert_eq!(marked, [("Look first at:", Mark::Strong), ("wasOpen", Mark::Em)]);
        assert_eq!(&p.text[p.code[0].clone()], "a.ts");
        assert_eq!(p.links.len(), 1);
        assert_eq!((&p.text[p.links[0].0.clone()], p.links[0].1.as_ref()), ("docs", "https://x.y/z"));
    }

    #[test]
    fn marks_that_are_not_emphasis_stay_as_typed() {
        for s in ["snake_case_name here", "2 * 3 * 4", "a ** b", "**never closed", "`*code*` here"] {
            let p = inline::markdown(s);
            assert!(p.marks.is_empty(), "{s:?} has no emphasis");
        }
        assert_eq!(inline::markdown("snake_case_name").text, "snake_case_name");
        assert_eq!(inline::markdown("\\*not em\\*").text, "*not em*");
        assert_eq!(inline::markdown("a [b] c").text, "a [b] c", "brackets with no address are text");
    }

    #[test]
    fn marks_nest() {
        let p = inline::markdown("***both*** and **bold `code` here** and ~~gone~~");
        assert_eq!(p.text, "both and bold code here and gone");
        let mut marked: Vec<(&str, Mark)> = p.marks.iter().map(|(r, m)| (&p.text[r.clone()], *m)).collect();
        marked.sort_by_key(|(s, _)| s.len());
        assert!(marked.contains(&("both", Mark::Strong)) && marked.contains(&("both", Mark::Em)));
        assert!(marked.contains(&("bold code here", Mark::Strong)));
        assert!(marked.contains(&("gone", Mark::Strike)));
        assert_eq!(&p.text[p.code[0].clone()], "code");
    }

    #[test]
    fn an_angle_bracket_address_is_a_link_and_a_bare_one_is_left_to_linked() {
        let p = inline::markdown("see <https://a.b/c> or https://d.e");
        assert_eq!(p.text, "see https://a.b/c or https://d.e");
        assert_eq!(p.links.len(), 1);
        let p = p.linked(None);
        assert_eq!(p.links.len(), 2, "the written-out address joins the one already made");
        let p = inline::markdown("[https://a.b](https://a.b)").linked(None);
        assert_eq!(p.links.len(), 1, "an address that is a link's words is not a second link");
    }

    #[test]
    fn a_picture_dropped_at_any_caret_keeps_the_words_around_it() {
        let text = "Why: the filter was slow.\n\nIt now runs on the keyboard — ünïcode too.\nA second line.\n\n- one\n- two";
        let picture = "![shot](https://example.com/a.png)";
        for caret in 0..=text.len() {
            let (before, after) = caret_split(text, caret);
            let at = caret_at(text, caret);
            assert!(at + 3 >= caret.min(text.len()), "caret {caret} moved back to {at}");
            assert!(
                !(text[..at].ends_with(char::is_alphanumeric)
                    && text[at..].starts_with(char::is_alphanumeric)),
                "caret {caret} splits a word at {at}"
            );
            assert_eq!(before, text[..at].trim_end_matches([' ', '\n']), "caret {caret}");
            assert_eq!(after, text[at..].trim_start_matches(' ').trim_start_matches('\n'), "caret {caret}");
            let joined = join_pictures(before, [(picture, after)]);
            let (first, rest) = split_pictures(&joined);
            assert_eq!(first, before.trim_matches('\n'), "caret {caret}");
            assert_eq!(
                rest,
                vec![(picture.to_string(), after.trim_matches('\n').to_string())],
                "caret {caret}"
            );
        }
    }

    #[test]
    fn the_line_after_a_drop_keeps_its_indent() {
        let text = "Steps:\n\n    indented code\n  - item";
        assert_eq!(caret_split(text, 6), ("Steps:", "    indented code\n  - item"));
    }

    #[test]
    fn a_picture_dropped_in_a_word_goes_after_the_word() {
        assert_eq!(caret_split("with the mouse, and lag", 13), ("with the mouse,", "and lag"));
        assert_eq!(caret_split("with the mouse, and lag", 15), ("with the mouse,", "and lag"));
    }

    #[test]
    fn a_picture_dropped_in_fenced_code_goes_after_the_fence() {
        let text = "Before.\n\n```\nlet a = 1;\nlet b = 2;\n```\n\nAfter.";
        let inside = text.find("let b").unwrap();
        assert_eq!(caret_split(text, inside), ("Before.\n\n```\nlet a = 1;\nlet b = 2;\n```", "After."));
    }

    #[test]
    fn a_dropped_recording_is_put_in_like_a_picture() {
        let src = "One.\n\nTwo.\n\n```\ncode\n\nmore\n```";
        let rec = murdock_core::artifact_files::description_line(
            murdock_core::forge::ProviderKind::Local,
            std::path::Path::new("/s/run.mp4"),
            "file:///s/run.mp4",
            "",
            "",
        );
        let pic = "![a](file:///s/a.png){: data-width='50' data-layout='center' }".to_string();
        for at in 0..=4 {
            let out = put_chunks(src, at, &[rec.clone(), pic.clone()]);
            let parts: Vec<&str> = chunks(&out).into_iter().map(|r| &out[r]).collect();
            let i = at.min(3);
            assert_eq!(parts[i], rec, "at {at}");
            assert_eq!(parts[i + 1], pic, "at {at}");
            let mut rest = parts.clone();
            rest.drain(i..i + 2);
            assert_eq!(rest.join("\n\n"), src, "at {at}");
        }
    }

    #[test]
    fn a_caption_stays_with_its_picture() {
        let src = "Intro.\n\n![a](https://x/1.png)\\\n*The list, after*\n\n![b](https://x/2.png){: data-caption='Two &#38; three' }\n\nEnd.";
        let b = blocks(src);
        assert_eq!(b.len(), 4, "{b:?}");
        assert!(matches!(&b[1], Block::Picture { caption: Some(c), .. } if c == "The list, after"));
        assert!(matches!(&b[2], Block::Picture { caption: Some(c), .. } if c == "Two & three"));
        let parts: Vec<&str> = chunks(src).into_iter().map(|r| &src[r]).collect();
        assert_eq!(parts[1], "![a](https://x/1.png)\\\n*The list, after*");
        assert_eq!(block_chunks(src), vec![0, 1, 2, 3]);
        let (first, rest) = split_pictures(src);
        assert_eq!(rest[0].0, parts[1]);
        assert_eq!(join_pictures(&first, rest.iter().map(|(p, t)| (p.as_str(), t.as_str()))), src);
        assert_eq!(
            move_chunk(src, 1, 3),
            "Intro.\n\n![b](https://x/2.png){: data-caption='Two &#38; three' }\n\nEnd.\n\n![a](https://x/1.png)\\\n*The list, after*"
        );
    }

    #[test]
    fn a_saved_description_reads_its_media_where_it_was_put() {
        let src = "Intro words.\n\n![before](https://example.com/a.png)\n\nMiddle words.\n\n![run.mp4](file:///tmp/run.mp4)\n\nLast words.";
        let (first, rest) = split_pictures(src);
        let saved = join_pictures(&first, rest.iter().map(|(p, t)| (p.as_str(), t.as_str())));
        assert_eq!(saved, src);
        let order: Vec<String> = blocks(&saved)
            .iter()
            .map(|b| match b {
                Block::Picture { url, .. } => format!("media {url}"),
                Block::Paragraph(p) => p.text.to_string(),
                _ => "other".into(),
            })
            .collect();
        assert_eq!(
            order,
            [
                "Intro words.",
                "media https://example.com/a.png",
                "Middle words.",
                "media file:///tmp/run.mp4",
                "Last words."
            ]
        );
    }
}
