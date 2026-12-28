//! A file among a pull request's attachments on a host that gives one no address of its own
//! (Bitbucket Cloud opens it in a panel on the pull request's page). It is known by its name, which is
//! made of its contents: one name is one file, whoever put it up, and bytes read back under it are
//! checked against it. So the hash is 128 bits, which nobody finds a second file for. In the app its place
//! is written `attachment:NAME`, which no link can be.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const SCHEME: &str = "attachment:";
const HASH: usize = 32;
/// The most of a file's own name that is kept, so the whole fits in the 255 a file name may have.
const STEM: usize = 200;

fn hash(bytes: &[u8]) -> String {
    crate::text::hex(&Sha256::digest(bytes)[..HASH / 2])
}

/// One attachment of a pull request, as the adapter's `attachments` lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// None where the host gives it none.
    pub name: Option<String>,
    /// Whether this account put it up, and none where the host does not say who did.
    pub mine: Option<bool>,
}

/// `file_name` without its ending, in letters every host's file names take, and the ending.
fn parts(file_name: &str) -> (String, Option<&str>) {
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()) => {
            (s, Some(e))
        }
        _ => (file_name, None),
    };
    let stem: String = stem
        .chars()
        .take(STEM)
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '-' })
        .collect();
    (stem, ext)
}

/// What a diagram's file has before its hash. No other name made here has a dot there, so a diagram's is never an
/// artifact's, whatever either is called.
const DIAGRAM: &str = ".diagram";

/// The name of the file a diagram is in.
pub fn diagram(stem: &str, ext: &str, bytes: &[u8]) -> String {
    let (stem, _) = parts(stem);
    format!("{stem}{DIAGRAM}-{}.{ext}", hash(bytes))
}

pub fn is_diagram(name: &str) -> bool {
    plain(name).is_some_and(|plain| hash_in(&plain).is_some())
}

/// A diagram's name without what says it is one.
fn plain(name: &str) -> Option<String> {
    name.contains(DIAGRAM).then(|| name.replacen(DIAGRAM, "", 1))
}

/// `file_name` with a hash of `bytes` in it.
pub fn name(file_name: &str, bytes: &[u8]) -> String {
    let (stem, ext) = parts(file_name);
    let short = hash(bytes);
    match ext {
        Some(e) => format!("{stem}-{short}.{e}"),
        None => format!("{stem}-{short}"),
    }
}

/// The hash in a name made here; none for any other name.
fn hash_in(name: &str) -> Option<&str> {
    let stem = match name.split_once('.') {
        Some((s, e)) if !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()) => s,
        Some(_) => return None,
        None => name,
    };
    let (_, short) = stem.rsplit_once('-')?;
    let plain = stem.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    (plain && short.len() == HASH && short.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then_some(short)
}

/// Whether `name` was made here of a file called `file_name`, with whatever in it.
pub fn is_of(name: &str, file_name: &str) -> bool {
    let (stem, ext) = parts(file_name);
    let end = ext.map(|e| format!(".{e}")).unwrap_or_default();
    hash_in(name).is_some_and(|h| name == format!("{stem}-{h}{end}"))
}

/// The file name `name` was made of, as far as it is kept.
pub fn given(name: &str) -> Option<String> {
    let cut = format!("-{}", hash_in(name)?);
    let at = name.rfind(&cut)?;
    Some(format!("{}{}", &name[..at], &name[at + cut.len()..]))
}

pub fn is_name(name: &str) -> bool {
    hash_in(name).is_some()
}

/// Whether `bytes` are what `name`, a diagram's or another's, was made of.
pub fn holds(name: &str, bytes: &[u8]) -> bool {
    hash_in(plain(name).as_deref().unwrap_or(name)) == Some(hash(bytes).as_str())
}

pub fn place(name: &str) -> String {
    format!("{SCHEME}{name}")
}

/// The attachment `page` is the place of, when it is one's and not a web address.
pub fn named(page: &str) -> Option<&str> {
    page.strip_prefix(SCHEME).filter(|n| is_name(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_the_files_own_and_its_contents() {
        for given in ["Perf-report.html", "Résumé.html", "a.b.html", "..", "x/y", "_", "no-extension"] {
            let n = name(given, b"<p>a</p>");
            assert!(is_name(&n) && holds(&n, b"<p>a</p>") && !holds(&n, b"<p>b</p>"), "{given}: {n}");
            assert_eq!(n, name(given, b"<p>a</p>"));
            assert_ne!(n, name(given, b"<p>b</p>"));
            assert_eq!(named(&place(&n)), Some(n.as_str()));
            assert_eq!(name(&super::given(&n).unwrap(), b"<p>a</p>"), n);
            assert!(is_of(&n, given) && !is_of(&n, &format!("Other-{given}")), "{given}: {n}");
        }
        assert!(name("Perf-report.html", b"").starts_with("Perf-report-"));
        let long = name(&format!("{}.html", "é".repeat(231)), b"x");
        assert!(long.len() <= 255 && is_name(&long), "{}", long.len());
    }

    #[test]
    fn a_diagrams_file_is_never_an_artifacts() {
        let h = "0a1b2c3d4e5f60718293a4b5c6d7e8f9";
        for called in
            ["Diagram", "Diagram.png", "a.diagram.png", &format!("x.diagram-{h}.png"), "..", "é", ""]
        {
            let (chart, other) = (diagram(called, "png", b"x"), name(called, b"x"));
            assert!(is_diagram(&chart) && holds(&chart, b"x") && !holds(&chart, b"y"), "{chart}");
            assert!(is_name(&other) && !is_diagram(&other), "{other}");
            assert!(
                !is_name(&chart) && named(&place(&chart)).is_none() && given(&chart).is_none(),
                "{chart}"
            );
            for file in ["Diagram.png", "Diagram.diagram.png", called, &chart, &other] {
                assert!(!is_of(&chart, file), "{chart} is taken for a version of {file}");
            }
        }
    }

    #[test]
    fn no_other_name_or_address_is_one() {
        for bad in [
            "",
            "a.html",
            "a-0a1b2c3d4e5f60718293a4b5c6d7e8f.html",
            "a-0a1b2c3d4e5f.html",
            "a-0A1B2C3D4E5F60718293A4B5C6D7E8F9.html",
            "../a-0a1b2c3d4e5f60718293a4b5c6d7e8f9.html",
            "a b-0a1b2c3d4e5f60718293a4b5c6d7e8f9",
        ] {
            assert!(!is_name(bad), "{bad}");
            assert_eq!(named(&place(bad)), None, "{bad}");
        }
        assert_eq!(named("https://x.test/a-0a1b2c3d4e5f60718293a4b5c6d7e8f9.html"), None);
    }
}
