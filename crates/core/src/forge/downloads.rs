//! A Bitbucket Cloud repository's Downloads: where pictures and artifacts go when the connection names no
//! other place (`artifact_files::goes`). They belong to the repository, not the pull request: everyone who can read
//! the repository reads them.
//!
//! A file goes up under a name made of its own name and its contents, and an artifact's page of its pull
//! request's number too, so a file sent again never replaces another (Downloads replaces a file of the same
//! name) and an address always means the same bytes, which is what the picture cache keys on.

/// The most a file read back from Downloads may be.
pub const MOST: u64 = 25 * 1024 * 1024;
/// How long a page somebody opens is waited for.
pub const A_PAGE: std::time::Duration = std::time::Duration::from_secs(60);

/// The name `file_name`, with `bytes` in it, goes up as: with the number of the pull request `pr` whose own it
/// is. A picture has none, as it may go up before its pull request is there.
pub fn name(pr: Option<u64>, file_name: &str, bytes: &[u8]) -> String {
    let name = crate::artifact_files::attached::name(file_name, bytes);
    pr.map_or(name.clone(), |pr| format!("pr{pr}-{name}"))
}

/// Whether `e` is the host saying that the workspace's plan has no Downloads.
pub fn not_in_the_plan(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<murdock_bitbucket::HttpError>().is_some_and(|h| h.status == 402))
}

/// The address a person opens, in the comment.
pub fn address(workspace: &str, repo: &str, name: &str) -> String {
    format!("https://bitbucket.org/{workspace}/{repo}/downloads/{name}")
}

/// The file `url` names in `workspace/repo`'s Downloads, when it is one there and nothing else: a
/// comment is written by whoever wrote it, and the token reads only its own repository's files.
pub fn named<'a>(url: &'a str, workspace: &str, repo: &str) -> Option<&'a str> {
    let rest = url.strip_prefix("https://bitbucket.org/")?;
    let mut parts = rest.split('/');
    let (w, r, d, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let safe = !name.is_empty()
        && !name.starts_with('.')
        && !["..", "?", "#", "%", "\\"].iter().any(|bad| name.contains(bad));
    (parts.next().is_none()
        && w.eq_ignore_ascii_case(workspace)
        && r.eq_ignore_ascii_case(repo)
        && d == "downloads"
        && safe)
        .then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_its_pull_request_its_own_and_its_contents() {
        let a = name(Some(7), "Perf report.html", b"<p>a</p>");
        assert!(a.starts_with("pr7-Perf-report-") && a.ends_with(".html"), "{a}");
        assert_ne!(a, name(Some(7), "Perf report.html", b"<p>b</p>"), "other bytes, another name");
        assert_eq!(a, name(Some(7), "Perf report.html", b"<p>a</p>"), "the same bytes, the same name");
        assert_ne!(a, name(Some(8), "Perf report.html", b"<p>a</p>"));
        let picture = name(None, "Shot 1.png", b"png");
        assert!(picture.starts_with("Shot-1-") && picture.ends_with(".png"), "{picture}");
        for odd in ["../x\"y", "a/b", "..", ".hidden", "a..b.html", "x.h/tml"] {
            let n = name(Some(1), odd, b"");
            assert!(!n.contains("..") && !n.contains('/'), "{odd}: {n}");
            let url = address("w", "r", &n);
            assert_eq!(named(&url, "w", "r"), Some(n.as_str()), "{odd}: it reads back");
        }
    }

    #[test]
    fn only_a_file_of_this_repositorys_downloads_is_read() {
        let url = address("acme", "webapp", "pr7-a-0011aa.html");
        assert_eq!(named(&url, "acme", "webapp"), Some("pr7-a-0011aa.html"));
        assert_eq!(named(&url, "acme", "other"), None);
        for bad in [
            "https://bitbucket.org/acme/webapp/downloads/",
            "https://bitbucket.org/acme/webapp/downloads/a/b",
            "https://bitbucket.org/acme/webapp/downloads/..",
            "https://bitbucket.org/acme/webapp/downloads/a%2f..",
            "https://bitbucket.org/acme/webapp/downloads/a?x=1",
            "https://bitbucket.org/acme/webapp/images/a.png",
            "http://bitbucket.org/acme/webapp/downloads/a.html",
            "https://bitbucket.org.evil/acme/webapp/downloads/a.html",
        ] {
            assert_eq!(named(bad, "acme", "webapp"), None, "{bad}");
        }
    }
}
