use std::io::Read as _;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawn {
    Table,
    Markdown,
    Diff,
    Text,
    File,
}

impl Drawn {
    pub fn of(path: &Path) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "csv" | "tsv" => Self::Table,
            "md" | "markdown" => Self::Markdown,
            "diff" | "patch" => Self::Diff,
            "json" | "jsonl" | "yaml" | "yml" | "toml" | "log" | "txt" | "xml" | "ini" | "env" | "sql"
            | "sh" | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "rb" | "java" | "kt" | "swift"
            | "c" | "h" | "cpp" | "cs" | "css" | "scss" | "graphql" | "proto" => Self::Text,
            _ => Self::File,
        }
    }
}

pub fn table(path: &Path, max: usize) -> Vec<Vec<String>> {
    let sep = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv")) { '\t' } else { ',' };
    first_rows(path, sep, max, 256 << 10).unwrap_or_default()
}

/// Read no further than they go, `part` bytes at first.
fn first_rows(path: &Path, sep: char, max: usize, mut part: u64) -> std::io::Result<Vec<Vec<String>>> {
    let all = crate::trace::metadata(path)?.len();
    loop {
        let mut bytes = Vec::with_capacity(part.min(all) as usize + 1);
        std::fs::File::open(path)?.take(part).read_to_end(&mut bytes)?;
        let whole = (bytes.len() as u64) < part;
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(e) if !whole && e.error_len().is_none() => {
                std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default()
            }
            Err(e) => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        };
        // One more than asked: the last there is may go on after what was read.
        let mut found = rows(text, sep, if whole { max } else { max.saturating_add(1) });
        if whole || found.len() > max {
            found.truncate(max);
            return Ok(found);
        }
        part = part.saturating_mul(4);
    }
}

pub fn rows(text: &str, sep: char, max: usize) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = vec![];
    let (mut row, mut cell, mut quoted, mut began) = (vec![], String::new(), false, false);
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut chars = text.chars().peekable();
    while out.len() < max {
        match chars.next() {
            Some('"') if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            Some('"') if quoted || cell.is_empty() => (quoted, began) = (!quoted, true),
            Some(c) if c == sep && !quoted => {
                row.push(std::mem::take(&mut cell));
                began = true;
            }
            Some('\r') if !quoted && chars.peek() == Some(&'\n') => {}
            at @ (None | Some('\n')) if at.is_none() || !quoted => {
                if began || !cell.trim().is_empty() {
                    row.push(std::mem::take(&mut cell));
                    out.push(std::mem::take(&mut row));
                }
                cell.clear();
                began = false;
                if at.is_none() {
                    break;
                }
            }
            Some(c) => cell.push(c),
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn rows_come_back_as_they_were_written(
            all in prop::collection::vec(prop::collection::vec("[ab,\t\"\n\r é]{0,5}", 2..4), 0..5),
            crlf: bool,
        ) {
            let quote = |c: &String| format!("\"{}\"", c.replace('"', "\"\""));
            let end = if crlf { "\r\n" } else { "\n" };
            let text: String =
                all.iter().map(|r| r.iter().map(quote).collect::<Vec<_>>().join(",") + end).collect();
            prop_assert_eq!(rows(&text, ',', usize::MAX), all);
        }

        #[test]
        fn the_first_rows_are_the_same_however_little_is_read_at_first(
            text in "[a,\"\n\r é]{0,60}",
            max in 0usize..6,
            part in 1u64..80,
        ) {
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), &text).unwrap();
            prop_assert_eq!(first_rows(file.path(), ',', max, part).unwrap(), rows(&text, ',', max));
        }
    }

    #[test]
    fn plain_rows_are_read_and_empty_lines_are_none() {
        assert_eq!(rows("a,5\" pipe,\n\n  \nlast,x,y", ',', 9), [["a", "5\" pipe", ""], ["last", "x", "y"]]);
        assert_eq!(rows("a\nb\nc", ',', 2).len(), 2);
    }
}
