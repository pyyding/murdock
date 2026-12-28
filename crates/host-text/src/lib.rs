//! The Mermaid charts of a markdown text, and the text of one without them. A host whose pages draw no chart is
//! sent only `HostText`, which nothing makes but taking the charts out.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use serde::Serialize;

/// A fence of Mermaid in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chart {
    /// From the fence's first mark to the last of its end.
    pub whole: Range<usize>,
    pub source: String,
}

/// A text as plain CommonMark reads it: all there is to know here of what is code and what is not.
#[derive(Debug, Default)]
pub struct Read {
    pub charts: Vec<Chart>,
    /// Every block of code, the charts too.
    pub code: Vec<Range<usize>>,
    /// Where each heading starts, and how deep it is.
    pub headings: Vec<(usize, usize)>,
}

fn is_mermaid(info: &str) -> bool {
    let word = info.split(|c: char| c.is_whitespace() || c == '{').next().unwrap_or_default();
    word.eq_ignore_ascii_case("mermaid")
}

pub fn read(text: &str) -> Read {
    let mut out = Read::default();
    let mut events = Parser::new_ext(text, Options::empty()).into_offset_iter();
    while let Some((event, at)) = events.next() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => out.headings.push((at.start, level as usize)),
            Event::Start(Tag::CodeBlock(kind)) => {
                let whole = at.start..at.start + text[at].trim_end_matches(['\n', '\r']).len();
                out.code.push(whole.clone());
                if matches!(kind, CodeBlockKind::Fenced(info) if is_mermaid(&info)) {
                    let mut source = String::new();
                    while let Some((Event::Text(said), _)) = events.next() {
                        source.push_str(&said);
                    }
                    source.truncate(source.trim_end_matches('\n').len());
                    out.charts.push(Chart { whole, source });
                }
            }
            _ => {}
        }
    }
    out
}

fn has_marks(text: &str) -> bool {
    text.contains("```") || text.contains("~~~")
}

/// Every chart of `text`, in order.
pub fn found(text: &str) -> Vec<Chart> {
    match has_marks(text) {
        true => read(text).charts,
        false => Vec::new(),
    }
}

/// Text that holds no chart. Every field of words a host that draws none is sent is of this type, so a new road to
/// it cannot forget them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct HostText(String);

impl HostText {
    /// `text` with the line `put` gives in the place of each chart, where that is no fence. The only way to make one.
    pub fn take_out(text: &str, mut put: impl FnMut(&Chart) -> String) -> Self {
        let mut out = text.to_string();
        // Words that a chart ended can go on from a line in its place, and be read as a fence themselves.
        loop {
            let charts = found(&out);
            if charts.is_empty() {
                return Self(out);
            }
            let line = |c: &Chart| Some(put(c)).filter(|l| !has_marks(l)).or(Some(String::new()));
            out = replaced(&out, &charts, |c| &c.whole, line);
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<HostText> for String {
    fn from(text: HostText) -> Self {
        text.0
    }
}

/// `text` with each range replaced by what `put` gives for it, or left.
pub fn replaced<T>(
    text: &str,
    all: &[T],
    at: impl Fn(&T) -> &Range<usize>,
    mut put: impl FnMut(&T) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for one in all {
        let Some(new) = put(one) else { continue };
        out.push_str(&text[from..at(one).start]);
        out.push_str(&new);
        from = at(one).end;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A part of a text as it is put together: the words, and the chart in them, as its first and last letters
    /// and what it says.
    type Part = (&'static str, Option<(&'static str, &'static str, &'static str)>);

    const PARTS: &[Part] = &[
        ("Why it broke.", None),
        ("# How", None),
        ("- one\n- two", None),
        ("```mermaid\na --> b\n```", Some(("```mermaid", "\n```", "a --> b"))),
        ("~~~Mermaid `x` {w=3}\na\n\nb\n~~~~", Some(("~~~Mermaid", "~~~~", "a\n\nb"))),
        ("Words\n   ````  MERMAID\n   a\n   ```\n   ````", Some(("````  M", "````", "a\n```"))),
        ("> ```mermaid\n> a\n> ```\n> said", Some(("```mermaid", "> ```", "a"))),
        ("- ```mermaid\n  a\n    b\n  ```", Some(("```mermaid", "\n  ```", "a\n  b"))),
        ("12. > ~~~ mermaid\n    > a\n    > ~~~", Some(("~~~ m", "> ~~~", "a"))),
        // One that nothing ends goes on to the end of what it stands in, and no further.
        ("- ```mermaid\n  graph TD", Some(("```mermaid", "graph TD", "graph TD"))),
        ("> ```mermaid\n> graph TD", Some(("```mermaid", "graph TD", "graph TD"))),
        // Marks in a line of words are no fence, nor is what other code holds.
        ("```example```", None),
        ("a ```mermaid``` b", None),
        ("```mer`maid\nstill words", None),
        ("```rust\nfn f() {}\n```", None),
        ("````md\n```mermaid\na\n```\n````", None),
        ("# Code\n\n    ```mermaid\n    a\n    ```", None),
        ("```rust mermaid\na\n```", None),
    ];

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

        /// The ranges are known from how the text was put together, not from any reader of it.
        #[test]
        fn a_chart_is_found_where_it_was_written(
            parts in prop::collection::vec(prop::sample::select(PARTS), 0..8),
            crlf in any::<bool>(),
        ) {
            let (mut text, mut want) = (String::new(), Vec::new());
            let end = if crlf { "\r\n" } else { "\n" };
            for (said, chart) in parts {
                let said = said.replace('\n', end);
                if let Some((first, last, source)) = chart {
                    let last = last.replace('\n', end);
                    let from = text.len() + said.find(first).unwrap();
                    let to = text.len() + said.rfind(&last).unwrap() + last.len();
                    want.push((from..to, source.to_string()));
                }
                text += &said;
                // A heading, so that no part goes on with the one before it.
                text += &format!("{end}{end}## Next{end}{end}");
            }
            let got: Vec<_> = found(&text).into_iter().map(|c| (c.whole, c.source)).collect();
            prop_assert_eq!(got, want, "{:?}", text);
        }
    }
}
