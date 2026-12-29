use std::sync::LazyLock;

use regex::Regex;

pub fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// "seven", and a number above ten in digits.
pub fn count(n: usize) -> String {
    const WORDS: [&str; 11] =
        ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    WORDS.get(n).map_or_else(|| n.to_string(), |w| w.to_string())
}

pub fn and(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}

pub fn one_or<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

/// The same with no more than `most` of them by name, and the rest counted.
pub fn some(names: &[String], most: usize) -> String {
    let named = if names.len() > most { most - 1 } else { names.len() };
    let rest = names.len() - named;
    let mut out: Vec<&str> = names[..named].iter().map(String::as_str).collect();
    let more = format!("{rest} more");
    out.extend((rest > 0).then_some(&*more));
    and(&out)
}

/// The first letter a capital, whatever the word is. `notice::capitalised` leaves names as they are.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
}

/// With a full stop, unless it has an end of its own.
pub fn sentence(said: &str) -> String {
    let stop = if said.ends_with(['.', '!', '?', '…']) { "" } else { "." };
    format!("{said}{stop}")
}

/// A commit's title in a sentence.
pub fn in_quotes(title: &str) -> String {
    format!("“{}”", truncate(title, 60))
}

/// What a program said, without what signs in: a name and password in an address, what an address asks with, a header,
/// `token=…`, and words that look like a key.
pub fn without_secrets(said: &str) -> String {
    static SECRETS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        let all = [
            (r"(?i)\b((?:proxy-)?authorization\W*[=:]\s*)[^\r\n]+", "$1…"),
            (
                r"(?i)([a-z][a-z0-9+.-]*://)(?:[^/\s'\x22]*|[^/\s'\x22@:]*:[0-9]*[^0-9/\s'\x22][^\s'\x22]*)@",
                "$1…@",
            ),
            (r"(?i)([a-z][a-z0-9+.-]*://[^\s'\x22?]*\?)[^\s'\x22]+", "$1…"),
            (r"(?i)[^\s/:@'\x22]+:[^\s/@'\x22]+@([a-z][a-z0-9-]*\.[a-z0-9.-]+)", "…@$1"),
            (r"(?i)\b(bearer\s+)[^\s'\x22]{8,}", "$1…"),
            (r"(?i)\b((?:basic|negotiate|digest)\s+)[a-z0-9._~+/=-]{14,}", "$1…"),
            (
                r"(?i)((?:token|secret|passw(?:or)?d|passphrase|pwd|api[_-]?key|access[_-]?key|private[_-]?key|\bpat|auth|credentials?|signature|\bsig)(?:s|[0-9]+|[_-][a-z0-9_-]*)?(?:[\x22']?\s*[=:]\s*|\s+[=:]\s*))(?:\x22[^\x22\r\n]*\x22?|'[^'\r\n]*'?|[^\s,;'\x22]+)",
                "$1…",
            ),
            (r"(?i)((?:^|\s)--?[a-z-]*(?:password|passphrase|token|secret|key)\s+)[^\s-][^\s]*", "$1…"),
            (
                r"\b(?:gh[a-z]_|github_pat_|gl[a-z]{2,5}-|xox[a-z]-|npm_|pypi-|sk-|sk_|ATATT|ATCTT|ATBB|AKIA|ASIA|AIza|eyJ|oy2|hf_|dop_v1_)[A-Za-z0-9._=-]{10,}",
                "…",
            ),
        ];
        all.into_iter().filter_map(|(pattern, stays)| Some((Regex::new(pattern).ok()?, stays))).collect()
    });
    static LONG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_+=-]{32,}").ok());
    let said = SECRETS
        .iter()
        .fold(said.to_string(), |said, (secret, stays)| secret.replace_all(&said, *stays).into_owned());
    let Some(long) = &*LONG else { return said };
    // No word is that long with all three in it. The hash of a commit has no capital.
    let of_no_word = |found: &regex::Captures| {
        let has = |is: fn(&u8) -> bool| found[0].as_bytes().iter().any(is);
        let is_one = has(u8::is_ascii_uppercase) && has(u8::is_ascii_lowercase) && has(u8::is_ascii_digit);
        if is_one { "…".to_string() } else { found[0].to_string() }
    };
    long.replace_all(&said, of_no_word).into_owned()
}

pub fn shell_word(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A path. One that starts with a dash is not taken for a flag.
pub fn shell_arg(s: &str) -> String {
    if s.starts_with('-') { shell_name(&format!("./{s}")) } else { shell_name(s) }
}

/// A name, which the program is given as it is.
pub fn shell_name(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_./@+-".contains(c));
    if plain { s.to_string() } else { shell_word(s) }
}

pub fn visible(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let hides = matches!(c as u32,
            0x00AD | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F
            | 0x2028..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0
            | 0xFFF9..=0xFFFB | 0xE0000..=0xE0FFF);
        match c {
            '\n' | '\t' => out.push(c),
            c if c.is_control() || hides => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// What a person is shown of a text that somebody else wrote, all of it on one line.
pub fn one_line(s: &str) -> String {
    visible(s).replace('\n', "\\n").replace('\t', "\\t")
}

/// The runs of items both lists hold, in order: where each is in `was`, and where it starts in `now`. Items there are
/// one of are paired first: the many empty lines and brackets of a file say nothing of where one is. Lists that share
/// almost nothing are compared for a moment only.
pub fn shared<T: Eq + std::hash::Hash + Ord>(was: &[T], now: &[T]) -> Vec<(std::ops::Range<usize>, usize)> {
    let start = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let end = was[start..].iter().rev().zip(now[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (was_end, now_end) = (was.len() - end, now.len() - end);
    let until = std::time::Instant::now() + std::time::Duration::from_millis(50);
    let (mid_was, mid_now) = (&was[start..was_end], &now[start..now_end]);
    let ops =
        similar::capture_diff_slices_deadline(similar::Algorithm::Patience, mid_was, mid_now, Some(until));
    let same = ops.into_iter().filter(|op| matches!(op, similar::DiffOp::Equal { .. }));
    let mid = same
        .map(|op| (start + op.old_range().start..start + op.old_range().end, start + op.new_range().start));
    let runs = std::iter::once((0..start, 0)).chain(mid).chain([(was_end..was.len(), now_end)]);
    runs.filter(|(run, _)| !run.is_empty()).collect()
}

/// Where the items of one list are in another.
pub struct Moves {
    runs: Vec<(std::ops::Range<usize>, usize)>,
    now: usize,
}

impl Moves {
    pub fn of<T: Eq + std::hash::Hash + Ord>(was: &[T], now: &[T]) -> Self {
        let mut runs = shared(was, now);
        runs.push((was.len()..was.len(), now.len()));
        Self { runs, now: now.len() }
    }

    /// `Ok` with its new place, or where it is gone `Err` with the one it would have, as far from the nearer item
    /// that is still there.
    pub fn now(&self, at: usize) -> Result<usize, usize> {
        let (mut from, mut to) = (0, 0);
        for (run, start) in &self.runs {
            if run.contains(&at) {
                return Ok(start + at - run.start);
            }
            if run.start > at {
                let (after, before) = (at - from, run.start - at);
                return Err(if after < before {
                    (to + after).min(*start)
                } else {
                    (*start).max(to + before) - before
                });
            }
            (from, to) = (run.end, start + run.len());
        }
        Err(self.now)
    }
}

/// FNV-1a. It names files and folders that are kept, so it stays the same number.
pub fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// `s` with each `%41` as the byte it stands for. One that is broken stays as it is written.
pub fn decode(s: &str) -> String {
    String::from_utf8_lossy(&decoded(s).0).into_owned()
}

/// The same where every `%` is one of a byte and the bytes are text. None else.
pub fn decode_whole(s: &str) -> Option<String> {
    let (out, whole) = decoded(s);
    String::from_utf8(out).ok().filter(|_| whole)
}

fn decoded(s: &str) -> (Vec<u8>, bool) {
    let b = s.as_bytes();
    let digit = |i: usize| b.get(i).and_then(|c| char::from(*c).to_digit(16));
    let mut out = Vec::with_capacity(b.len());
    let (mut i, mut whole) = (0, true);
    while i < b.len() {
        match (b[i], digit(i + 1), digit(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, ..) => {
                whole &= c != b'%';
                out.push(c);
                i += 1;
            }
        }
    }
    (out, whole)
}

/// A path as an address writes it: percent-encoded, and its slashes stay.
pub fn encode(path: &str) -> String {
    path.split('/').map(murdock_http::urlencode).collect::<Vec<_>>().join("/")
}

/// `path` from the folder `at`, both from the checkout's root. None where it leaves the checkout.
pub fn join(at: &str, path: &str) -> Option<String> {
    let mut out: Vec<&str> = at.split('/').filter(|s| !s.is_empty()).collect();
    if path.starts_with('/') {
        return None;
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(out.pop()?),
            part => out.push(part),
        }
    }
    Some(out.join("/"))
}

/// The character that the HTML entity `name` stands for: `amp` of `&amp;`, `#39` of `&#39;`.
pub fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        number => {
            let digits = number.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

/// The SHA-256 of `bytes`, in hex.
pub fn sha256(bytes: impl AsRef<[u8]>) -> String {
    use sha2::Digest as _;
    hex(&sha2::Sha256::digest(bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// The bytes `hex` wrote so.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    // `from_str_radix` reads a sign too.
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_fnv1a_so_a_cached_file_keeps_its_name_across_builds() {
        assert_eq!(fnv(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn a_path_with_a_space_is_one_word() {
        assert_eq!(shell_arg("/opt/a/bin"), "/opt/a/bin");
        assert_eq!(shell_arg("/Mac Apps/it's"), r"'/Mac Apps/it'\''s'");
    }

    #[test]
    fn an_item_is_found_where_it_moved_to_or_where_it_stood() {
        fn moved_to(was: &[&str], now: &[&str], at: usize) -> Result<usize, usize> {
            Moves::of(was, now).now(at)
        }
        let was = ["a", "b", "", "c", ""];
        assert_eq!(moved_to(&was, &was, 2), Ok(2));
        assert_eq!(moved_to(&was, &["x", "y", "a", "b", "", "c", ""], 4), Ok(6), "lines came before it");
        assert_eq!(moved_to(&was, &["a", "", "c", ""], 1), Err(1), "gone: what followed it is there");
        assert_eq!(moved_to(&was, &["a", "B", "", "c", ""], 1), Err(1), "written anew where it was");
        assert_eq!(moved_to(&was, &["a", "b", ""], 3), Err(3), "nothing followed");
        let (was, now) = (["one", "}", "}", "a", "}", "}"], ["}", "}", "a", "}", "}", "}", "}", "two"]);
        assert_eq!(moved_to(&was, &now, 3), Ok(2), "brackets draw it nowhere");
        assert_eq!(moved_to(&was, &[], 0), Err(0));
        let now = ["new", "new", "new", "B", "", "c", ""];
        assert_eq!(moved_to(&["a", "b", "", "c", ""], &now, 1), Err(3), "next to what followed it");
    }

    #[test]
    fn a_plain_path_is_one_word_as_it_is_and_anything_else_is_quoted() {
        assert_eq!(super::shell_arg("apps/web"), "apps/web");
        assert_eq!(super::shell_arg("apps/x;rm -rf ~"), "'apps/x;rm -rf ~'");
        assert_eq!(super::shell_arg("it's"), "'it'\\''s'");
        assert_eq!(super::shell_arg(""), "''");
        assert_eq!(super::shell_arg("--help"), "./--help");
        assert_eq!(super::shell_name("-work"), "-work");
        assert_eq!(super::shell_name("My Work"), "'My Work'");
    }

    #[test]
    fn nothing_hides_in_visible_text() {
        assert_eq!(visible("a\tb\n"), "a\tb\n");
        assert_eq!(visible("x\r\u{1b}[2K\u{202e}y\u{200b}"), "x\\u{d}\\u{1b}[2K\\u{202e}y\\u{200b}");
    }

    #[test]
    fn helpers() {
        assert_eq!(plural(1), "");
        assert_eq!(plural(2), "s");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
        assert_eq!(shell_word("it's"), "'it'\\''s'");
    }
}
