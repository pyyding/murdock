//! A picture that a text shows by its path on this computer, as an agent writes one: `![](/tmp/shot.png)`. The file goes
//! up in its place, or the text stays. Code, plain words and links are the writer's own. The words of a quote are somebody
//! else's, and make no file go up.

use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::attachments::{StaysHere, kept_in};
use crate::artifact_files::scan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed<'a> {
    pub href: Range<usize>,
    pub written: &'a str,
    /// None where the path is one of this computer and no file is there.
    pub file: Option<PathBuf>,
}

/// Every one of `text`. A relative path counts only where it is a file from `cwd`: on a host it may be one of the
/// repository. What the store keeps is `kept_in`'s.
pub fn typed<'a>(text: &'a str, cwd: Option<&Path>) -> Vec<Typed<'a>> {
    let kept = kept_in(text);
    let free = |at: &Range<usize>| !kept.iter().any(|k| k.href.start < at.end && at.start < k.href.end);
    of(text, scan::written(text).into_iter().filter(free), cwd)
}

/// Every one of an HTML page whose file is there, or whose address is a `file://`. Any other may be a script's.
pub fn in_page(html: &str) -> Vec<Typed<'_>> {
    let mut all = of(html, scan::tags(html).into_iter(), None);
    all.retain(|t| t.file.is_some() || t.written.starts_with("file://"));
    all
}

fn of<'a>(text: &'a str, at: impl Iterator<Item = Range<usize>>, cwd: Option<&Path>) -> Vec<Typed<'a>> {
    let one = |href: Range<usize>| {
        let written = &text[href.clone()];
        let file = file_of(written, cwd);
        (file.is_some() || of_this_computer(written)).then_some(Typed { href, written, file })
    };
    at.filter_map(one).collect()
}

/// `//host/x.png` is an address of the web, and GitLab writes its own files as `/uploads/…`.
fn of_this_computer(written: &str) -> bool {
    let absolute =
        written.starts_with('/') && !written.starts_with("//") && !written.starts_with("/uploads/");
    absolute || written.starts_with("~/") || written.starts_with("file://")
}

/// The file an address leads to: as it is written, or with its `%20` and `\_` read.
pub fn file_of(written: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let path = match written.strip_prefix("file://") {
        Some(path) => path.strip_prefix("localhost").unwrap_or(path),
        None => written,
    };
    let plain = unescaped(path);
    let ways = [path.to_string(), crate::text::decode(path), crate::text::decode(&plain), plain];
    ways.iter().filter_map(|p| full(p, cwd)).find(|p| p.is_file())
}

/// `path` with a `~/` as the home folder, from `cwd` where it is relative.
pub fn full(path: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    match path.strip_prefix("~/") {
        Some(rest) => Some(crate::brand::home()?.join(rest)),
        None if path.starts_with('/') => Some(path.into()),
        None => Some(cwd?.join(path)),
    }
}

fn unescaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut all = path.chars().peekable();
    while let Some(c) = all.next() {
        let next = all.peek().is_some_and(char::is_ascii_punctuation);
        out.push(if c == '\\' && next { all.next().unwrap_or(c) } else { c });
    }
    out
}

/// `text` with each relative path that is a file from `cwd` written whole, as only the command knows where it runs.
pub fn from_here(text: &str, cwd: &Path) -> String {
    let all = typed(text, Some(cwd)).into_iter().filter(|t| !of_this_computer(t.written));
    let all = all.filter(|t| !quoted(text, t.href.start));
    let all: Vec<_> = all.filter_map(|t| Some((t.href, t.file?.to_str()?.to_string()))).collect();
    put(text, all)
}

/// Whether `at` is on a line of a quote, in a list too.
pub fn quoted(text: &str, at: usize) -> bool {
    let line = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let marks = |c: char| c.is_whitespace() || c.is_ascii_digit() || "-*+.)".contains(c);
    text[line..at].trim_start_matches(marks).starts_with('>')
}

/// Whether the address at `at` is a quote's, of a file that is not here: somebody else's words, which go out as they are.
pub fn elsewhere(text: &str, at: usize, file: Option<&Path>) -> bool {
    file.is_none() && quoted(text, at)
}

/// Why the file of a text stays here. One goes up only from the checkout at `root`, or from the temporary folder or
/// `/tmp` where it is the person's own, with links and `..` followed.
pub fn stays_for(file: &Path, root: Option<&Path>) -> Option<&'static str> {
    let Ok(real) = file.canonicalize() else { return Some("cannot be read") };
    let within = |dir: &Path| dir.canonicalize().is_ok_and(|dir| real.starts_with(dir));
    match root.is_some_and(within) {
        true => None,
        false if !within(&std::env::temp_dir()) && !within(Path::new("/tmp")) => {
            Some("is outside this checkout, the temporary folder and /tmp")
        }
        false => (!own(&real)).then_some("is a temporary file another user owns"),
    }
}

/// Whether the user running this owns `path`.
pub fn own(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid cannot fail and touches no memory.
    let me = unsafe { libc::getuid() };
    std::fs::metadata(path).is_ok_and(|m| m.uid() == me)
}

/// `text` with the address that `file` gives for each. One that may not go up from the checkout at `root`, or is not
/// there, stops it before any is asked for, unless the host has it already in `before`.
pub fn filed(
    text: &str,
    before: &str,
    root: Option<&Path>,
    mut file: impl FnMut(&Path, &str) -> Result<String>,
) -> Result<String> {
    let mut go = Vec::new();
    for t in typed(text, None) {
        if elsewhere(text, t.href.start, t.file.as_deref()) {
            continue;
        }
        let why = match &t.file {
            _ if quoted(text, t.href.start) => Some(StaysHere::quoted(&t)),
            None => Some(StaysHere::typed(&t)),
            Some(file) => stays_for(file, root).map(|why| StaysHere::place(&t, why)),
        };
        match why {
            None => go.push(t),
            Some(_) if holds(before, t.written) => {}
            Some(why) => return Err(why.into()),
        }
    }
    let hrefs = go.into_iter().filter_map(|t| Some((t.href, t.file?, t.written)));
    let hrefs = hrefs.map(|(at, path, written)| Ok((at, file(&path, written)?))).collect::<Result<_>>()?;
    Ok(put(text, hrefs))
}

/// Refuses a text that shows one still, but for what the host has already in `before`.
pub fn none(text: &str, before: &str) -> Result<()> {
    let stays = |t: &Typed| elsewhere(text, t.href.start, t.file.as_deref()) || holds(before, t.written);
    let left = typed(text, None).into_iter().find(|t| !stays(t));
    left.map_or(Ok(()), |t| Err(StaysHere::typed(&t).into()))
}

fn holds(text: &str, written: &str) -> bool {
    typed(text, None).iter().any(|t| t.written == written)
}

fn put(text: &str, all: Vec<(Range<usize>, String)>) -> String {
    let mut out = text.to_string();
    for (at, href) in all.into_iter().rev() {
        scan::put_href(&mut out, at, &href);
    }
    out
}
