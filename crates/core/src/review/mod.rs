pub mod again;
pub mod ahead;
pub mod attachments;
pub mod drafts;
pub mod drawn;
pub mod edit;
pub mod kept_files;
pub mod kinds;
pub mod library;
pub mod order;
pub mod pending;
pub mod private;
pub mod quote;
pub mod seen;
pub mod settings;
pub mod typed;
pub mod viewed;
pub mod words;

use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum Scope {
    Staged,
    Unstaged,
    Uncommitted,
    PullRequest(u64),
    Commit(String),
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scope::Staged => f.write_str("staged"),
            Scope::Unstaged => f.write_str("unstaged"),
            Scope::Uncommitted => f.write_str("uncommitted"),
            Scope::PullRequest(n) => write!(f, "pull-request:{n}"),
            Scope::Commit(sha) => f.write_str(sha),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub scope: Scope,
    pub files: Vec<FileDiff>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Deleted,
    Modified,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    pub held: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub id: String,
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub context: String,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    /// Shared with whoever draws it: one line of a source map can be many megabytes.
    pub text: Arc<str>,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub no_newline: bool,
    pub emphasis: Vec<std::ops::Range<usize>>,
}

/// So many characters of a line are shown: a file that a program wrote can be one line of many megabytes.
pub const LONGEST_LINE: usize = 10_000;

/// What is shown of a line. Its work is bounded, however long the line is.
pub fn shown_of(line: &str) -> &str {
    if line.len() <= LONGEST_LINE {
        return line;
    }
    line.char_indices().nth(LONGEST_LINE).map_or(line, |(end, _)| &line[..end])
}

/// What a line that is shown in part says of the rest. None where it is shown whole.
pub fn cut_says(line: &str) -> Option<String> {
    (shown_of(line).len() < line.len())
        .then(|| format!("First {} characters of {}", most_shown(), size(line.len())))
}

/// How many characters are shown of a line, as it is said.
pub fn most_shown() -> String {
    format!("{},{:03}", LONGEST_LINE / 1000, LONGEST_LINE % 1000)
}

fn size(bytes: usize) -> String {
    match bytes {
        1_000_000.. => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{} kB", bytes.div_ceil(1000)),
    }
}

/// How many unchanged lines git leaves round a change (`Git::DIFF_ARGS`): fewer after one, and the file ends there.
pub const CONTEXT: usize = 3;

impl FileDiff {
    /// Whether the file has lines over and under hunk `h` that the diff leaves out. `len` is how many lines its
    /// new side has, once that was read. Until then a change that ends just `CONTEXT` lines before the file does
    /// is taken to have more under it.
    pub fn hides(&self, h: usize, len: Option<usize>) -> (bool, bool) {
        let Some(hunk) = self.hunks.get(h) else { return (false, false) };
        if matches!(self.status, FileStatus::Added | FileStatus::Deleted) {
            return (false, false);
        }
        let first = |h: &Hunk| first_line_of(h.new_start, h.new_count);
        let end = |h: &Hunk| first(h) + h.new_count;
        let over = h.checked_sub(1).map_or(1, |before| end(&self.hunks[before])) < first(hunk);
        let under = match (self.hunks.get(h + 1), len) {
            (Some(next), _) => end(hunk) < first(next),
            (None, Some(len)) => end(hunk) as usize <= len,
            (None, None) => {
                let left = hunk.lines.iter().rev().take_while(|l| l.kind == LineKind::Context);
                left.clone().count() >= CONTEXT && !left.clone().any(|l| l.no_newline)
            }
        };
        (over, under)
    }

    pub fn lines_of(&self, kind: LineKind) -> usize {
        let held = self.held.map_or(0, |(a, r)| match kind {
            LineKind::Added => a,
            LineKind::Removed => r,
            LineKind::Context => 0,
        });
        held + self.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == kind).count()
    }

    pub fn old_side(&self, new_side: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut cursor = 0usize;
        for hunk in &self.hunks {
            let first_new = first_line_of(hunk.new_start, hunk.new_count);
            let start = (first_new as usize).saturating_sub(1).min(new_side.len());
            out.extend(new_side[cursor.min(start)..start].iter().map(|l| (*l).to_string()));
            out.extend(hunk.lines.iter().filter(|l| l.kind != LineKind::Added).map(|l| l.text.to_string()));
            cursor = start + hunk.new_count as usize;
        }
        out.extend(new_side[cursor.min(new_side.len())..].iter().map(|l| (*l).to_string()));
        out
    }

    pub fn expand(&mut self, h: usize, above: bool, count: u32, new_side: &[&str]) -> bool {
        let Some(hunk) = self.hunks.get(h) else { return false };
        let first_new = first_line_of(hunk.new_start, hunk.new_count);
        let end_new = first_new + hunk.new_count;
        let first_old = first_line_of(hunk.old_start, hunk.old_count);
        // The lines after a hunk are as far from the base's as its ends are, not its starts.
        let offset = match above {
            true => first_new as i64 - first_old as i64,
            false => end_new as i64 - (first_old + hunk.old_count) as i64,
        };
        let context = |n: u32| Line {
            kind: LineKind::Context,
            text: new_side.get(n as usize - 1).copied().unwrap_or_default().into(),
            old_no: Some((n as i64 - offset) as u32),
            new_no: Some(n),
            no_newline: false,
            emphasis: Vec::new(),
        };
        if above {
            let bound = if h > 0 {
                let p = &self.hunks[h - 1];
                first_line_of(p.new_start, p.new_count) + p.new_count
            } else {
                1
            };
            let from = first_new.saturating_sub(count).max(bound);
            if from >= first_new {
                return false;
            }
            let added: Vec<Line> = (from..first_new).map(context).collect();
            let hunk = &mut self.hunks[h];
            let k = added.len() as u32;
            hunk.lines.splice(0..0, added);
            hunk.new_start = from;
            hunk.old_start = (from as i64 - offset) as u32;
            hunk.new_count += k;
            hunk.old_count += k;
            if h > 0 && from == bound {
                let tail = self.hunks.remove(h);
                let p = &mut self.hunks[h - 1];
                p.lines.extend(tail.lines);
                p.new_count += tail.new_count;
                p.old_count += tail.old_count;
            }
        } else {
            let bound = match self.hunks.get(h + 1) {
                Some(n) => first_line_of(n.new_start, n.new_count),
                None => new_side.len() as u32 + 1,
            };
            let to = end_new.saturating_add(count).min(bound);
            if to <= end_new {
                return false;
            }
            let added: Vec<Line> = (end_new..to).map(context).collect();
            let hunk = &mut self.hunks[h];
            let k = added.len() as u32;
            if hunk.new_count == 0 {
                hunk.new_start = first_new;
            }
            if hunk.old_count == 0 {
                hunk.old_start = first_old;
            }
            hunk.lines.extend(added);
            hunk.new_count += k;
            hunk.old_count += k;
            if to == bound && h + 1 < self.hunks.len() {
                let next = self.hunks.remove(h + 1);
                let hunk = &mut self.hunks[h];
                hunk.lines.extend(next.lines);
                hunk.new_count += next.new_count;
                hunk.old_count += next.old_count;
            }
        }
        true
    }
}

impl Diff {
    pub fn added(&self) -> usize {
        self.lines_of(LineKind::Added)
    }

    pub fn removed(&self) -> usize {
        self.lines_of(LineKind::Removed)
    }

    fn lines_of(&self, kind: LineKind) -> usize {
        self.files.iter().map(|f| f.lines_of(kind)).sum()
    }

    pub fn hold_back(&mut self, budget: usize) -> usize {
        let mut kept = 0;
        let mut held = 0;
        for f in &mut self.files {
            let lines: usize = f.hunks.iter().map(|h| h.lines.len()).sum();
            if kept + lines <= budget || kept == 0 {
                kept += lines;
                continue;
            }
            f.held = Some((f.lines_of(LineKind::Added), f.lines_of(LineKind::Removed)));
            f.hunks = Vec::new();
            held += 1;
        }
        held
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        self.files.iter().flat_map(|f| &f.hunks).position(|h| h.id == id)
    }

    pub fn locate(&self, path: &str, to: Option<u32>, from: Option<u32>) -> Option<(&Hunk, &Line)> {
        let f = self.files.iter().find(|f| f.path == path)?;
        f.hunks.iter().find_map(|h| {
            h.lines
                .iter()
                .find(|l| match to {
                    Some(n) => l.new_no == Some(n),
                    None => from.is_some() && l.old_no == from,
                })
                .map(|l| (h, l))
        })
    }
}

pub const SHOWN_LINES: usize = 150_000;

pub fn parse(text: &str, scope: Scope) -> Diff {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut hunk: Option<Hunk> = None;
    let (mut old_no, mut new_no) = (0u32, 0u32);

    fn close(files: &mut [FileDiff], hunk: &mut Option<Hunk>) {
        if let (Some(h), Some(f)) = (hunk.take(), files.last_mut()) {
            f.hunks.push(h);
        }
    }

    for raw in text.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix("diff --git ") {
            close(&mut files, &mut hunk);
            let (old, new) = split_git_header(rest.strip_suffix('\r').unwrap_or(rest));
            files.push(FileDiff {
                path: new,
                old_path: Some(old),
                status: FileStatus::Modified,
                binary: false,
                hunks: Vec::new(),
                held: None,
            });
            continue;
        }
        let Some(file) = files.last_mut() else { continue };

        if let Some(rest) = line.strip_prefix("@@ ") {
            close(&mut files, &mut hunk);
            let file = files.last_mut().expect("file pushed above");
            if let Some((os, oc, ns, nc, ctx)) = parse_hunk_header(rest) {
                old_no = os;
                new_no = ns;
                hunk = Some(Hunk {
                    id: format!("{}:{}:h{}", file.path, scope, file.hunks.len() + 1),
                    old_start: os,
                    old_count: oc,
                    new_start: ns,
                    new_count: nc,
                    context: ctx,
                    lines: Vec::new(),
                });
            }
            continue;
        }

        if let Some(h) = hunk.as_mut() {
            if line == r"\ No newline at end of file" {
                if let Some(last) = h.lines.last_mut() {
                    last.no_newline = true;
                }
                continue;
            }
            let (kind, text) = match line.chars().next() {
                Some('+') => (LineKind::Added, &line[1..]),
                Some('-') => (LineKind::Removed, &line[1..]),
                Some(' ') => (LineKind::Context, &line[1..]),
                None => (LineKind::Context, ""),
                _ => continue,
            };
            let (o, n) = match kind {
                LineKind::Context => (Some(old_no), Some(new_no)),
                LineKind::Added => (None, Some(new_no)),
                LineKind::Removed => (Some(old_no), None),
            };
            if kind != LineKind::Added {
                old_no += 1;
            }
            if kind != LineKind::Removed {
                new_no += 1;
            }
            h.lines.push(Line {
                kind,
                text: text.into(),
                old_no: o,
                new_no: n,
                no_newline: false,
                emphasis: Vec::new(),
            });
            continue;
        }

        if line.starts_with("new file mode") {
            file.status = FileStatus::Added;
            file.old_path = None;
        } else if line.starts_with("deleted file mode") {
            file.status = FileStatus::Deleted;
        } else if let Some(from) = line.strip_prefix("rename from ") {
            file.status = FileStatus::Renamed;
            file.old_path = Some(unquote(from));
        } else if let Some(to) = line.strip_prefix("rename to ") {
            file.path = unquote(to);
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            file.binary = true;
        }
    }
    close(&mut files, &mut hunk);

    for f in &mut files {
        if f.status == FileStatus::Modified && f.old_path.as_deref() == Some(f.path.as_str()) {
            f.old_path = None;
        }
    }
    for f in &mut files {
        for h in &mut f.hunks {
            mark_intraline(&mut h.lines);
        }
    }
    Diff { scope, files }
}

fn mark_intraline(lines: &mut [Line]) {
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != LineKind::Removed {
            i += 1;
            continue;
        }
        let removed_start = i;
        while i < lines.len() && lines[i].kind == LineKind::Removed {
            i += 1;
        }
        let added_start = i;
        while i < lines.len() && lines[i].kind == LineKind::Added {
            i += 1;
        }
        let pairs = (added_start - removed_start).min(i - added_start);
        for k in 0..pairs {
            let (old, new) = (removed_start + k, added_start + k);
            // The words of a line that is shown in part are not compared: on two bundles it took minutes.
            if [old, new].iter().any(|at| shown_of(&lines[*at].text).len() < lines[*at].text.len()) {
                continue;
            }
            let (a, b) = word_changes(&lines[old].text, &lines[new].text);
            lines[old].emphasis = a;
            lines[new].emphasis = b;
        }
    }
}

pub(crate) fn first_line_of(start: u32, count: u32) -> u32 {
    start + u32::from(count == 0)
}

pub(crate) fn written_start(first_line: u32, count: u32) -> u32 {
    first_line.saturating_sub(u32::from(count == 0))
}

const REWRITE_NOT_EDIT_BELOW: f32 = 0.5;

fn word_changes(old: &str, new: &str) -> (Vec<std::ops::Range<usize>>, Vec<std::ops::Range<usize>>) {
    let diff = similar::TextDiff::from_words(old, new);
    if diff.ratio() < REWRITE_NOT_EDIT_BELOW {
        return (Vec::new(), Vec::new());
    }
    let (mut o, mut n) = (0usize, 0usize);
    let (mut old_marks, mut new_marks) = (Vec::new(), Vec::new());
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            similar::ChangeTag::Equal => {
                o += len;
                n += len;
            }
            similar::ChangeTag::Delete => {
                old_marks.push(o..o + len);
                o += len;
            }
            similar::ChangeTag::Insert => {
                new_marks.push(n..n + len);
                n += len;
            }
        }
    }
    (merge(old_marks), merge(new_marks))
}

fn merge(marks: Vec<std::ops::Range<usize>>) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for m in marks {
        match out.last_mut() {
            Some(last) if last.end == m.start => last.end = m.end,
            _ => out.push(m),
        }
    }
    out
}

/// git's `diff --git a/<old> b/<new>` cannot be split on spaces: a path may hold ` b/`. Either side may
/// be in quotes of its own.
fn split_git_header(rest: &str) -> (String, String) {
    let side = |p: &str, of: &str| {
        let path = unquote(p);
        path.strip_prefix(of).map(str::to_string).unwrap_or(path)
    };
    let quoted = match rest.starts_with('"') {
        true => closing_quote(rest).map(|end| (end + 1, end + 2)),
        false => rest.ends_with('"').then(|| rest.find(" \"b/")).flatten().map(|i| (i, i + 1)),
    };
    if let Some((old, new)) = quoted.and_then(|(end, from)| Some((rest.get(..end)?, rest.get(from..)?))) {
        return (side(old, "a/"), side(new, "b/"));
    }
    let mut candidates = rest.match_indices(" b/").map(|(i, _)| i).peekable();
    let mut fallback = None;
    while let Some(i) = candidates.next() {
        let old = rest[..i].strip_prefix("a/").unwrap_or(&rest[..i]);
        let new = &rest[i + 3..];
        if old == new {
            return (old.to_string(), new.to_string());
        }
        if candidates.peek().is_none() {
            fallback = Some((old.to_string(), new.to_string()));
        }
    }
    fallback.unwrap_or_else(|| (rest.to_string(), rest.to_string()))
}

/// Where the quotes `p` starts with end.
fn closing_quote(p: &str) -> Option<usize> {
    let mut escaped = false;
    p.bytes().enumerate().skip(1).find_map(|(i, b)| {
        let ends = b == b'"' && !escaped;
        escaped = b == b'\\' && !escaped;
        ends.then_some(i)
    })
}

/// A path as it is. A patch has one in quotes, with bytes spelled out, unless it is plain ASCII: git has
/// no `-z` for those.
fn unquote(p: &str) -> String {
    let Some(inside) = p.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return p.to_string() };
    let mut out = Vec::with_capacity(inside.len());
    let mut bytes = inside.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'\\' => match bytes.next() {
                Some(b'a') => 7,
                Some(b'b') => 8,
                Some(b't') => b'\t',
                Some(b'n') => b'\n',
                Some(b'v') => 11,
                Some(b'f') => 12,
                Some(b'r') => b'\r',
                Some(high @ b'0'..=b'3') => {
                    let octal = |b: Option<u8>| b.unwrap_or(b'0') & 7;
                    (high & 7) << 6 | octal(bytes.next()) << 3 | octal(bytes.next())
                }
                Some(other) => other,
                None => b,
            },
            b => b,
        });
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_hunk_header(rest: &str) -> Option<(u32, u32, u32, u32, String)> {
    let (ranges, ctx) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(' ')?;
    let (os, oc) = parse_range(old.strip_prefix('-')?)?;
    let (ns, nc) = parse_range(new.strip_prefix('+')?)?;
    Some((os, oc, ns, nc, ctx.trim().to_string()))
}

fn parse_range(r: &str) -> Option<(u32, u32)> {
    match r.split_once(',') {
        Some((s, c)) => Some((s.parse().ok()?, c.parse().ok()?)),
        None => Some((r.parse().ok()?, 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_range_is_written_as_the_line_before_it() {
        assert_eq!((first_line_of(5, 0), first_line_of(5, 3)), (6, 5), "`-5,0` sits after line 5");
        for count in [0, 1, 4] {
            assert_eq!(written_start(first_line_of(7, count), count), 7);
        }
        assert_eq!(written_start(1, 0), 0, "an empty file's range is `+0,0`");
    }

    const SAMPLE: &str = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,4 +1,5 @@
 pub mod config;
-pub mod forge;
+pub mod forge;
+pub mod git;
 
 pub fn x() {}
@@ -20,3 +21,3 @@ fn tail() {
 a
-b
+c
 d
diff --git a/new.txt b/new.txt
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/new.txt
@@ -0,0 +1 @@
+hello
\\ No newline at end of file
diff --git a/old name.txt b/new name.txt
similarity index 90%
rename from old name.txt
rename to new name.txt
index 4444444..5555555 100644
--- a/old name.txt
+++ b/new name.txt
@@ -1 +1 @@
-x
+y
diff --git a/gone.rs b/gone.rs
deleted file mode 100644
index 6666666..0000000
--- a/gone.rs
+++ /dev/null
@@ -1,2 +0,0 @@
-one
-two
diff --git a/img.png b/img.png
index 7777777..8888888 100644
Binary files a/img.png and b/img.png differ
";

    #[test]
    fn parses_files_hunks_and_ids() {
        let d = parse(SAMPLE, Scope::PullRequest(7));
        assert_eq!(d.files.len(), 5);

        let lib = &d.files[0];
        assert_eq!(lib.path, "src/lib.rs");
        assert_eq!(lib.status, FileStatus::Modified);
        assert_eq!(lib.old_path, None);
        assert_eq!(lib.hunks.len(), 2);
        assert_eq!(lib.hunks[0].id, "src/lib.rs:pull-request:7:h1");
        assert_eq!(lib.hunks[1].id, "src/lib.rs:pull-request:7:h2");
        assert_eq!(lib.hunks[1].context, "fn tail() {");
        assert_eq!((lib.hunks[1].old_start, lib.hunks[1].new_start), (20, 21));

        let l = &lib.hunks[0].lines;
        assert_eq!(l[0].kind, LineKind::Context);
        assert_eq!((l[0].old_no, l[0].new_no), (Some(1), Some(1)));
        assert_eq!(l[1].kind, LineKind::Removed);
        assert_eq!((l[1].old_no, l[1].new_no), (Some(2), None));
        assert_eq!(l[2].kind, LineKind::Added);
        assert_eq!((l[2].old_no, l[2].new_no), (None, Some(2)));
        assert_eq!(l[3].text.as_ref(), "pub mod git;");
        assert_eq!((l[4].old_no, l[4].new_no), (Some(3), Some(4)));

        let new = &d.files[1];
        assert_eq!(new.status, FileStatus::Added);
        assert!(new.hunks[0].lines[0].no_newline);
        assert_eq!(new.hunks[0].id, "new.txt:pull-request:7:h1");

        let renamed = &d.files[2];
        assert_eq!(renamed.status, FileStatus::Renamed);
        assert_eq!(renamed.old_path.as_deref(), Some("old name.txt"));
        assert_eq!(renamed.path, "new name.txt");
        assert_eq!(renamed.hunks[0].id, "new name.txt:pull-request:7:h1");

        let gone = &d.files[3];
        assert_eq!(gone.status, FileStatus::Deleted);
        assert_eq!(gone.path, "gone.rs");
        assert_eq!(gone.hunks[0].lines.len(), 2);
        assert_eq!(gone.hunks[0].id, "gone.rs:pull-request:7:h1");

        let bin = &d.files[4];
        assert!(bin.binary);
        assert!(bin.hunks.is_empty());

        assert_eq!(d.added(), 5);
        assert_eq!(d.removed(), 5);
    }

    #[test]
    fn locate_finds_the_line_a_host_comment_is_on() {
        let d = parse(SAMPLE, Scope::PullRequest(7));
        let (h, l) = d.locate("new.txt", Some(1), None).unwrap();
        assert_eq!((h.id.as_str(), &*l.text), ("new.txt:pull-request:7:h1", "hello"));
        let (h, l) = d.locate("gone.rs", None, Some(2)).unwrap();
        assert_eq!(
            (h.id.as_str(), &*l.text, l.kind),
            ("gone.rs:pull-request:7:h1", "two", LineKind::Removed)
        );
        assert!(d.locate("new.txt", Some(9), None).is_none());
        assert!(d.locate("nope.txt", Some(1), None).is_none());
    }

    #[test]
    fn scope_strings_match_codiff() {
        assert_eq!(Scope::Staged.to_string(), "staged");
        assert_eq!(Scope::Unstaged.to_string(), "unstaged");
        assert_eq!(Scope::PullRequest(12).to_string(), "pull-request:12");
        assert_eq!(Scope::Commit("abc".into()).to_string(), "abc");
    }

    #[test]
    fn empty_input_is_empty_diff() {
        assert!(parse("", Scope::Staged).files.is_empty());
    }
}

#[cfg(test)]
mod intraline_tests {
    use super::*;

    fn lines(text: &str) -> Vec<Line> {
        let diff = parse(text, Scope::Staged);
        diff.files[0].hunks[0].lines.clone()
    }

    #[test]
    fn changed_words_are_marked_on_both_sides_of_an_edit() {
        let ls = lines(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n-let total = price * count;\n+let total = price * quantity;\n context\n",
        );
        assert_eq!(&ls[0].text[ls[0].emphasis[0].clone()], "count;");
        assert_eq!(&ls[1].text[ls[1].emphasis[0].clone()], "quantity;");
        assert!(ls[2].emphasis.is_empty());
    }

    #[test]
    fn rewrites_and_unpaired_lines_get_no_marks() {
        let ls = lines(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n-alpha beta gamma\n+completely different words here\n+an extra added line\n",
        );
        assert!(ls.iter().all(|l| l.emphasis.is_empty()), "{ls:?}");
    }
}

#[cfg(test)]
mod expand_tests {
    use super::*;

    const TWO_HUNKS: &str = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -3,2 +3,2 @@\n l3\n-old4\n+new4\n@@ -9,2 +9,2 @@\n l9\n-old10\n+new10\n";

    fn new_side() -> Vec<String> {
        (1..=12).map(|n| format!("l{n}")).collect()
    }

    #[test]
    fn expands_above_and_below_with_matching_numbers_and_merges_when_hunks_meet() {
        let text = new_side();
        let side: Vec<&str> = text.iter().map(String::as_str).collect();
        let mut d = parse(TWO_HUNKS, Scope::Staged);
        let f = &mut d.files[0];

        assert!(f.expand(0, true, 5, &side));
        assert_eq!(f.hunks[0].new_start, 1);
        assert_eq!(f.hunks[0].lines[0].text.as_ref(), "l1");
        assert_eq!((f.hunks[0].lines[0].old_no, f.hunks[0].lines[0].new_no), (Some(1), Some(1)));
        assert!(!f.expand(0, true, 5, &side), "already at the top");

        assert!(f.expand(0, false, 2, &side));
        assert_eq!(f.hunks.len(), 2);
        assert_eq!(f.hunks[0].lines.last().unwrap().text.as_ref(), "l6");
        assert!(f.expand(0, false, 20, &side), "reaches the next hunk");
        assert_eq!(f.hunks.len(), 1, "merged");
        let nums: Vec<u32> = f.hunks[0].lines.iter().filter_map(|l| l.new_no).collect();
        assert_eq!(nums, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

        assert!(f.expand(0, false, 20, &side));
        assert_eq!(f.hunks[0].lines.last().unwrap().text.as_ref(), "l12");
        assert!(!f.expand(0, false, 20, &side), "end of file");
    }

    #[test]
    fn lines_shown_below_a_hunk_have_the_bases_numbers() {
        let text = new_side();
        let side: Vec<&str> = text.iter().map(String::as_str).collect();
        let head = "diff --git a/f b/f\n--- a/f\n+++ b/f\n";
        for (hunk, less) in [
            ("@@ -3,1 +3,3 @@\n l3\n+l4\n+l5\n", 2),
            ("@@ -2,0 +3,2 @@\n+l3\n+l4\n", 2),
            ("@@ -3,2 +2,0 @@\n-a\n-b\n", -2),
        ] {
            let mut d = parse(&format!("{head}{hunk}"), Scope::Staged);
            for (above, by) in [(false, 2), (false, 1), (true, 1), (false, 1)] {
                assert!(d.files[0].expand(0, above, by, &side));
            }
            let hunk = &d.files[0].hunks[0];
            let last = hunk.lines.last().unwrap();
            assert_eq!(last.old_no.unwrap() as i64, last.new_no.unwrap() as i64 - less, "{hunk:?}");
            let first = &hunk.lines[0];
            assert_eq!(
                (first.old_no, first.new_no),
                (Some(hunk.old_start), Some(hunk.new_start)),
                "{hunk:?}"
            );
            assert_eq!(first.old_no, first.new_no, "nothing is changed above it");
        }
    }

    #[test]
    fn growing_by_every_line_there_is_reaches_the_end_without_overflowing() {
        let text = new_side();
        let side: Vec<&str> = text.iter().map(String::as_str).collect();
        let mut d = parse(TWO_HUNKS, Scope::Staged);
        let f = &mut d.files[0];
        while f.expand(0, false, u32::MAX, &side) {}
        assert_eq!(f.hunks.len(), 1, "merged on the way");
        assert_eq!(f.hunks[0].lines.last().unwrap().text.as_ref(), "l12");
    }
}

#[cfg(test)]
mod old_side_tests {
    use super::*;

    #[test]
    fn the_words_of_a_line_that_is_shown_in_part_are_not_compared() {
        let of = |n: usize| {
            let line = "word ".repeat(n / 5);
            let diff = format!("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-{line}old\n+{line}new\n");
            parse(&diff, Scope::Staged).files[0].hunks[0]
                .lines
                .iter()
                .map(|l| l.emphasis.len())
                .collect::<Vec<_>>()
        };
        assert_eq!(of(100), [1, 1]);
        assert_eq!(of(LONGEST_LINE), [0, 0]);
    }

    const DIFF: &str = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -3,2 +3,2 @@\n l3\n-old4\n+new4\n@@ -7,1 +6,0 @@\n-gone7\n@@ -9,2 +8,2 @@\n l9\n-old10\n+new10\n";

    #[test]
    fn the_old_side_comes_back_out_of_the_new_one() {
        let new = ["l1", "l2", "l3", "new4", "l5", "l6", "l8", "l9", "new10", "l11", "l12"];
        let old = parse(DIFF, Scope::Staged).files[0].old_side(&new);
        assert_eq!(old, ["l1", "l2", "l3", "old4", "l5", "l6", "gone7", "l8", "l9", "old10", "l11", "l12"]);
    }

    #[test]
    fn a_deleted_file_is_its_hunks_and_an_added_one_has_no_old_side() {
        let deleted = "diff --git a/f b/f\ndeleted file mode 100644\n--- a/f\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-one\n-two\n";
        assert_eq!(parse(deleted, Scope::Staged).files[0].old_side(&[]), vec!["one", "two"]);
        let added =
            "diff --git a/f b/f\nnew file mode 100644\n--- /dev/null\n+++ b/f\n@@ -0,0 +1,2 @@\n+one\n+two\n";
        assert!(parse(added, Scope::Staged).files[0].old_side(&["one", "two"]).is_empty());
    }

    #[test]
    fn a_change_past_the_budget_keeps_its_counts_but_not_its_lines() {
        let text = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,0 +1,2 @@\n+one\n+two\n\
                    diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1,1 +1,1 @@\n-old\n+new\n";
        let mut d = parse(text, Scope::Staged);
        assert_eq!(d.hold_back(1_000), 0);
        assert_eq!(d.hold_back(2), 1);
        assert!(!d.files[0].hunks.is_empty(), "the first file is always kept");
        assert!(d.files[1].hunks.is_empty());
        assert_eq!(d.files[1].held, Some((1, 1)));
        assert_eq!((d.added(), d.removed()), (3, 1));
    }
}
