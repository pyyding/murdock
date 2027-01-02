//! An HTML artifact's page as it is shown, on the desktop and on the phone (`docs/artifacts.md`, "Showing a
//! page"): where it is read from, and the policy that goes with it. Somebody else wrote it, so it is untrusted.

use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};

use super::{Artifact, Kind, page_file};
use crate::artifact_files::{Kind as Why, Refused, attached};
use crate::forge::Forge;

pub use super::elsewhere::from_other_sites;

/// The most of a page that is shown.
pub const MOST: u64 = 8 * 1024 * 1024;

/// What a page may do where it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowed {
    pub scripts: bool,
    /// Scripts, styles, fonts and pictures from other sites over https.
    pub remote: bool,
}

pub fn policy(to: Allowed) -> String {
    let web = if to.remote { " https:" } else { "" };
    let (scripts, workers) = match to.scripts {
        true => (format!("'unsafe-inline' 'unsafe-eval' data: blob:{web}"), "blob:"),
        false => ("'none'".into(), "'none'"),
    };
    format!(
        "default-src 'none'; script-src {scripts}; style-src 'unsafe-inline' data:{web}; img-src data: blob:{web}; \
         font-src data:{web}; media-src data: blob:; worker-src {workers}; connect-src 'none'; frame-src 'none'; \
         form-action 'none'; base-uri 'none'"
    )
}

/// `html` with its policy in it, after any doctype, so the page keeps its mode.
pub fn with_policy(html: &str, to: Allowed) -> String {
    after_doctype(html, &format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">", policy(to)))
}

fn after_doctype(html: &str, meta: &str) -> String {
    // These alone are no words to a browser: after any other the body is open, and a policy there is none.
    let start = html.len() - html.trim_start_matches(['\t', '\n', '\x0c', '\r', ' ']).len();
    let doctype = html[start..].get(..9).is_some_and(|d| d.eq_ignore_ascii_case("<!doctype"));
    match doctype.then(|| html[start..].find('>')).flatten() {
        Some(end) => {
            let at = start + end + 1;
            format!("{}\n{meta}{}", &html[..at], &html[at..])
        }
        None => format!("{meta}\n{html}"),
    }
}

/// Whether `a` has a page to show, and not its text alone.
pub fn runs(a: &Artifact) -> bool {
    a.kind == Kind::Html && (a.comment.is_none() || a.page.is_some())
}

/// `a`'s page as it was written: its own text, or the page it names, read by `page_file`.
pub fn html(
    a: &Artifact,
    from: Option<(&dyn Forge, u64)>,
    conn: Option<&crate::config::Connection>,
) -> Result<String> {
    let Some(url) = a.page.as_deref() else {
        small(a.body.len() as u64)?;
        return Ok(a.body.clone());
    };
    let (forge, pr) = from.context("no pull request is open to read the page from")?;
    of_file(&page_file(forge, conn, pr, url, a.author_id.as_deref())?)
}

fn small(size: u64) -> Result<()> {
    match size > MOST {
        true => bail!("it is {} MB, over the {} MB this shows", size.div_ceil(1 << 20), MOST >> 20),
        false => Ok(()),
    }
}

/// The text of a page or a document in `file`.
pub fn of_file(file: &Path) -> Result<String> {
    let bytes = steady(file, MOST + 1, false)?.unwrap_or_default();
    text_of(file, bytes)
}

/// The text of any `file`, or `None` where it holds none: that is said by its first bytes, however large it is.
pub fn text_of_any(file: &Path) -> Result<Option<String>> {
    steady(file, MOST + 1, true)?.map(|bytes| text_of(file, bytes)).transpose()
}

/// How the text of any `file` begins, and whether that is all of it: enough for a small picture of it. `None`
/// where it holds none.
pub fn start_of_any(file: &Path) -> Result<Option<(String, bool)>> {
    steady(file, START, true)?.map(|bytes| begins(file, &bytes, START)).transpose()
}

/// How the text of the document in `file` begins: some more than `most` bytes of it, where there are more.
pub fn start_of(file: &Path, most: usize) -> Result<String> {
    // A letter that `most` cuts is whole.
    let most = most as u64 + 8;
    Ok(begins(file, &steady(file, most, false)?.unwrap_or_default(), most)?.0)
}

fn begins(file: &Path, bytes: &[u8], most: u64) -> Result<(String, bool)> {
    let all = (bytes.len() as u64) < most;
    let bytes = unmarked(bytes);
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        // Its last letter goes on after what was read.
        Err(e) if !all && e.error_len().is_none() => std::str::from_utf8(&bytes[..e.valid_up_to()])?,
        Err(e) => return Err(no_text_in(file, e)),
    };
    Ok((text.to_string(), all))
}

/// How much of a long text stands for it until all of it is asked for.
pub const START: u64 = 64 << 10;

/// What a file was when it was looked at: another stamp is another text. `None` where it is not here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp(pub Option<(u64, std::time::SystemTime)>);

impl Stamp {
    pub fn of(file: &Path) -> Self {
        Stamp(std::fs::metadata(file).ok().and_then(|about| Some((about.len(), about.modified().ok()?))))
    }

    /// Whether it was written to less than `ago` before now.
    fn within(&self, ago: Duration) -> bool {
        self.0.is_some_and(|(_, at)| at.elapsed().is_ok_and(|since| since < ago))
    }
}

/// A file's time is no finer than this: written to twice within it, it says the same.
const TICK: Duration = Duration::from_millis(20);

/// How often a file that is written to meanwhile is read again, and how long after.
const TRIES: usize = 5;
const PAUSE: Duration = Duration::from_millis(5);

/// Of a text that ends inside a letter: whoever wrote it this short a while ago is still writing.
const WRITES: Duration = Duration::from_secs(10);

const WRITTEN_TO: &str = "it is being written to";

/// Whether `e` says that the file is written to now, so that it may be read a moment later.
pub fn is_written_to(e: &anyhow::Error) -> bool {
    e.to_string() == WRITTEN_TO
}

/// The first `most` bytes of `file` as they stood at one moment: never the beginning of one text with the end of
/// another that was written over it meanwhile. `None` where it `may_hold_none` and holds no text.
fn steady(file: &Path, most: u64, may_hold_none: bool) -> Result<Option<Vec<u8>>> {
    settled(TRIES, || {
        let before = Stamp::of(file);
        let mut open = open(file)?;
        let mut bytes = Vec::new();
        if may_hold_none {
            open.by_ref().take(HEAD).read_to_end(&mut bytes)?;
            if bytes.iter().any(no_text) {
                return Ok((None, true));
            }
        }
        let len = open.metadata()?.len();
        small(len)?;
        bytes.reserve_exact((len.min(most) as usize + 1).saturating_sub(bytes.len()));
        open.take(most - bytes.len() as u64).read_to_end(&mut bytes)?;
        small(bytes.len() as u64)?;
        Ok((Some(bytes), before == Stamp::of(file) && !before.within(TICK)))
    })
}

/// What `read` gives once it says that nothing was written meanwhile, or once it reads the same again, with more after
/// it or not: a log somebody writes to only grows. After nothing at all anything may come.
fn settled(
    tries: usize,
    mut read: impl FnMut() -> Result<(Option<Vec<u8>>, bool)>,
) -> Result<Option<Vec<u8>>> {
    let mut was: Option<Vec<u8>> = None;
    for _ in 0..tries {
        let (now, still) = read()?;
        let grew = |was: &Vec<u8>| {
            now.as_ref().is_some_and(|now| now == was || !was.is_empty() && now.starts_with(was))
        };
        if still || was.as_ref().is_some_and(grew) {
            return Ok(now);
        }
        was = now;
        std::thread::sleep(PAUSE);
    }
    bail!(WRITTEN_TO)
}

const NOT_UTF8: &str = "its text is not UTF-8";

/// The mark some editors begin a file with would stand before the doctype, which then counts for nothing.
fn unmarked(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
}

/// `git` looks as far for what no text holds.
const HEAD: u64 = 8000;

fn no_text(b: &u8) -> bool {
    *b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x07 | 0x08 | 0x0c | 0x1b)
}

/// `file`, where it may be shown.
fn open(file: &Path) -> Result<std::fs::File> {
    // Looked at first: opening what is no file can wait for ever.
    let about = match crate::trace::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!("its file is not here any more"),
        about => about?,
    };
    if !about.is_file() {
        bail!("it is not a file");
    }
    Ok(std::fs::File::open(file)?)
}

fn text_of(file: &Path, mut bytes: Vec<u8>) -> Result<String> {
    bytes.drain(..bytes.len() - unmarked(&bytes).len());
    String::from_utf8(bytes).map_err(|e| no_text_in(file, e.utf8_error()))
}

/// Why all of `file` is no text.
fn no_text_in(file: &Path, e: std::str::Utf8Error) -> anyhow::Error {
    let half = e.error_len().is_none() && Stamp::of(file).within(WRITES);
    anyhow!(if half { WRITTEN_TO } else { NOT_UTF8 })
}

/// Where `a`'s page is, for a person who cannot be shown it here.
pub fn whereabouts(a: &Artifact) -> Option<String> {
    let page = a.page.as_deref()?;
    Some(match attached::named(page) {
        Some(name) => format!("It is among the pull request's attachments: {name}"),
        None => format!("It is at {page}"),
    })
}

/// The refusal in `e`, when it is that the person has not allowed the adapter what it needs.
pub fn not_allowed(e: &anyhow::Error) -> Option<String> {
    let refused = e.chain().find_map(|c| c.downcast_ref::<Refused>())?;
    let says = refused.message.trim_end_matches('.');
    (refused.kind == Why::NotAllowed && !refused.message.is_empty())
        .then(|| format!("{}.", crate::notice::capitalised(says)))
}

/// Whether scripts of `html`'s own would run in it, were they let: a page without them misses nothing.
pub fn has_scripts(html: &str) -> bool {
    tags(html, "script").next().is_some()
}

/// For a web view that Murdock cannot set up itself, as the phone's. Its policy says nothing of a `<link>` that
/// only opens a connection or looks a name up (`preconnect`, `dns-prefetch`), so cut off no page has a `<link>`
/// at all: each is made a comment. Nothing but these letters starts one, and what else it loads is refused then anyway.
pub fn for_a_plain_view(html: &str, to: Allowed) -> String {
    let mut out = with_policy(html, to);
    if !to.remote {
        for at in tags(&out, "link").collect::<Vec<_>>() {
            out.replace_range(at + 1..at + 2, "!");
        }
    }
    // The first of these in a page settles it, so the page's own comes too late.
    after_doctype(&out, "<meta http-equiv=\"x-dns-prefetch-control\" content=\"off\">")
}

/// Where `<name` is in `html`, in letters of any case.
fn tags<'a>(html: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    html.match_indices('<').map(|(at, _)| at).filter(move |at| {
        html.as_bytes()[at + 1..].get(..name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Allowed; 4] = [
        Allowed { scripts: false, remote: false },
        Allowed { scripts: false, remote: true },
        Allowed { scripts: true, remote: false },
        Allowed { scripts: true, remote: true },
    ];

    #[test]
    fn the_policy_goes_after_the_doctype_so_the_page_keeps_its_mode() {
        for to in ALL {
            let got = with_policy("  <!DOCTYPE html>\n<html><p>x</p></html>", to);
            assert!(
                got.starts_with("  <!DOCTYPE html>\n<meta http-equiv=\"Content-Security-Policy\""),
                "{got}"
            );
            assert!(got.ends_with("\n<html><p>x</p></html>"));
            let bare = with_policy("<p>x</p>", to);
            assert!(bare.starts_with("<meta http-equiv=\"Content-Security-Policy\""), "{bare}");
        }
    }

    #[test]
    fn the_start_of_a_text_is_cut_between_two_letters_and_says_whether_it_is_all() {
        let dir = tempfile::tempdir().unwrap();
        let start = |holds: &[u8]| {
            let file = dir.path().join("a.log");
            std::fs::write(&file, holds).unwrap();
            start_of_any(&file).map_err(|e| e.to_string())
        };
        let most = START as usize;
        assert_eq!(start(b"\xef\xbb\xbfone\n"), Ok(Some(("one\n".into(), true))));
        assert_eq!(start(b""), Ok(Some((String::new(), true))));
        for before in 0..4 {
            let text = "x".repeat(before) + &"\u{1f600}".repeat(most / 4 + 9);
            let (cut, all) = start(text.as_bytes()).unwrap().unwrap();
            assert!(
                text.starts_with(&cut) && (most - 3..=most).contains(&cut.len()) && !all,
                "{}",
                cut.len()
            );
        }
        assert_eq!(start(b"PK\x03\x04"), Ok(None));
        for wrong in [b"caf\xe9 ".to_vec(), [b"\xe9 ".to_vec(), vec![b'x'; most]].concat()] {
            assert_eq!(start(&wrong), Err(NOT_UTF8.into()));
        }
        assert!(start(&vec![b'x'; MOST as usize + 1]).unwrap_err().contains("over the 8 MB"));
    }

    /// A made-up file: what it holds at each read, and whether nothing was written to it during that.
    fn reads(of: &[(&str, bool)]) -> Result<String, String> {
        let mut at = of.iter();
        let read =
            || at.next().map(|(says, still)| (Some(says.as_bytes().to_vec()), *still)).context("too often");
        settled(TRIES, read).map(|b| String::from_utf8(b.unwrap()).unwrap()).map_err(|e| e.to_string())
    }

    #[test]
    fn a_text_written_to_while_it_is_read_is_whole_or_not_shown() {
        assert_eq!(reads(&[("old", true)]), Ok("old".into()));
        assert_eq!(reads(&[("one", false), ("one two", false)]), Ok("one two".into()), "a log that grows");
        assert_eq!(
            reads(&[("new old", false), ("new new", false), ("new new", false)]),
            Ok("new new".into())
        );
        assert_eq!(reads(&[("new old", false), ("", false), ("n", true)]), Ok("n".into()), "it shrank");
        assert_eq!(reads(&[("", false), ("ne", false), ("new", true)]), Ok("new".into()), "written anew");
        assert_eq!(reads(&[("", false), ("", false)]), Ok("".into()));
        let ever: Vec<String> = (0..TRIES).map(|n| n.to_string()).collect();
        let ever: Vec<_> = ever.iter().map(|says| (says.as_str(), false)).collect();
        assert_eq!(reads(&ever), Err(WRITTEN_TO.into()));
    }

    #[test]
    fn a_text_that_ends_inside_a_letter_is_still_written_only_just_after() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.log");
        std::fs::write(&file, b"gr\xc3").unwrap();
        assert!(is_written_to(&text_of_any(&file).unwrap_err()));
        let old = std::time::SystemTime::now() - WRITES;
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        assert_eq!(text_of_any(&file).unwrap_err().to_string(), NOT_UTF8);
    }

    /// What a browser takes for words opens the body, where a policy counts for nothing.
    #[test]
    fn the_policy_comes_before_anything_a_browser_takes_for_words() {
        for words in ["\u{a0}", "\u{b}", "\u{85}", "\u{3000}", "\u{feff}", "x", "\0"] {
            let got = with_policy(&format!("{words}<!doctype html><img src=//a.test>"), ALL[0]);
            assert!(got.starts_with("<meta http-equiv=\"Content-Security-Policy\""), "{got:?}");
        }
        assert!(
            with_policy("\t\n\x0c\r <!doctype html><p>", ALL[0])
                .starts_with("\t\n\x0c\r <!doctype html>\n<meta")
        );
    }

    #[test]
    fn nothing_from_another_site_loads_until_asked() {
        for to in ALL {
            let said = policy(to);
            let of = |src: &str| said.split("; ").find(|d| d.starts_with(src)).unwrap().to_string();
            for src in ["style-src", "img-src", "font-src"] {
                assert_eq!(of(src).contains("https:"), to.remote, "{said}");
            }
            assert_eq!(of("script-src").contains("https:"), to.remote && to.scripts, "{said}");
            assert_eq!(of("script-src") == "script-src 'none'", !to.scripts, "{said}");
            for shut in ["connect-src 'none'", "frame-src 'none'", "form-action 'none'", "base-uri 'none'"] {
                assert!(said.contains(shut), "{shut} in {said}");
            }
        }
    }

    #[test]
    fn a_page_cut_off_in_a_plain_view_has_no_link_that_opens_a_connection() {
        let html = "<!doctype html><LiNk rel=preconnect href=//a.test><link\nrel=dns-prefetch href=//b.test>\
                    é<LINK/rel=icon><p>a &lt;link></p><a href=#x>links</a>";
        let cut = for_a_plain_view(html, ALL[0]);
        assert!(!cut.to_lowercase().contains("<link"), "{cut}");
        assert!(cut.contains("<p>a &lt;link></p><a href=#x>links</a>"), "{cut}");
        assert!(cut.starts_with("<!doctype html>\n<meta http-equiv=\"x-dns-prefetch-control\""), "{cut}");
        assert!(for_a_plain_view(html, ALL[1]).contains("<LiNk rel=preconnect"), "asked for, styles load");
    }

    #[test]
    fn a_file_is_read_up_to_the_limit_and_else_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("report.html");
        let says = |file: &Path| of_file(file).unwrap_err().to_string();
        assert_eq!(says(&file), "its file is not here any more");
        assert_eq!(says(dir.path()), "it is not a file");
        std::fs::write(&file, vec![b'x'; MOST as usize]).unwrap();
        assert_eq!(of_file(&file).unwrap().len() as u64, MOST);
        std::fs::write(&file, vec![b'x'; MOST as usize + 1]).unwrap();
        assert_eq!(says(&file), "it is 9 MB, over the 8 MB this shows");
        std::fs::write(&file, "\u{feff}<!doctype html>").unwrap();
        assert_eq!(of_file(&file).unwrap(), "<!doctype html>", "the policy goes after the doctype");
        std::fs::write(&file, b"caf\xe9 au lait").unwrap();
        assert_eq!(says(&file), "its text is not UTF-8");
    }

    #[test]
    fn a_page_says_whether_it_has_scripts() {
        assert!(has_scripts("<p>x</p><SCRIPT src=a></SCRIPT>"));
        assert!(!has_scripts("<p>a script, &lt;script></p>"));
    }
}
