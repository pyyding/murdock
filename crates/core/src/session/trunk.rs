//! The repository as its trunk has it on origin, as it was last fetched: what its page shows. The working tree has no
//! part in it.

use super::Session;
use crate::git::{Commit, Git};
use anyhow::{Context as _, Result};
use std::{hash::Hasher as _, path::PathBuf};

/// Where trunk stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrunkAt {
    pub branch: String,
    pub sha: String,
    /// Read as origin has it. Without an origin it is the branch here.
    pub on_origin: bool,
}

/// All the page is drawn from, read at one commit.
#[derive(Debug, Clone)]
pub struct TrunkRead {
    pub at: TrunkAt,
    pub commit: Commit,
    /// Every file, by its path.
    pub files: Vec<String>,
    pub readme: Option<Readme>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readme {
    pub path: String,
    pub text: String,
}

impl Readme {
    pub fn is_markdown(&self) -> bool {
        let ending = self.path.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase());
        matches!(ending.as_deref(), Some("md" | "markdown" | "mdown" | "mkd"))
    }
}

/// The file that says what a repository is: one at the top, then in `.github`, then in `docs`, and Markdown before any
/// other. GitHub shows the one in `.github` before the top one, which is about the project's own work there.
pub fn readme_of<S: AsRef<str>>(files: &[S]) -> Option<&str> {
    let rank = |path: &str| {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let place = ["", ".github", "docs"].iter().position(|d| d.eq_ignore_ascii_case(dir))?;
        let name = name.to_ascii_lowercase();
        let kind = ["readme.md", "readme.markdown", "readme", "readme.txt", "readme.rst", "readme.adoc"];
        Some((place, kind.iter().position(|k| *k == name)?))
    };
    files.iter().map(AsRef::as_ref).filter_map(|p| Some((rank(p)?, p))).min().map(|(_, path)| path)
}

/// The file a link or a picture in `from` names, by its path from the top. None for an address, a place in the same
/// text, and what is outside the repository.
pub fn linked_file(from: &str, link: &str) -> Option<String> {
    let path = link.split(['#', '?']).next().filter(|p| !p.is_empty())?;
    let scheme = path.split_once(':').is_some_and(|(s, _)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if scheme || path.starts_with("//") {
        return None;
    }
    let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
    let at = if path.starts_with('/') { "" } else { folder };
    let decoded = crate::text::decode(path);
    crate::text::join(at, decoded.trim_start_matches('/')).filter(|at| !at.is_empty())
}

impl Git {
    /// Where trunk stands on origin, and here where there is no origin that has it.
    pub fn trunk_at(&self) -> Result<TrunkAt> {
        let branch = self.trunk()?;
        if let Some(sha) = self.remote_tip("origin", &branch) {
            return Ok(TrunkAt { branch, sha, on_origin: true });
        }
        let sha = self.rev_parse(&branch).with_context(|| format!("{branch} has no commit yet"))?;
        Ok(TrunkAt { branch, sha, on_origin: false })
    }
}

impl Session {
    /// Where trunk's files are read: from its commits, never from a folder's files on disk.
    pub fn trunk_git(&self) -> Result<Git> {
        self.review_git()
    }

    pub fn trunk_at(&self) -> Result<TrunkAt> {
        self.trunk_git()?.trunk_at()
    }

    /// Reads the page at `at`. Asks no host.
    pub fn read_trunk(&self, at: TrunkAt) -> Result<TrunkRead> {
        let git = self.trunk_git()?;
        let commit = git.commit_of(&at.sha)?;
        let files = git.list_files(Some(&at.sha))?;
        let readme = readme_of(&files).map(str::to_string);
        let text = |path: String| Some(Readme { text: read_through(&git, &at.sha, &path).ok()?, path });
        let readme = readme.and_then(text).filter(|r| !r.text.contains('\0'));
        Ok(TrunkRead { at, commit, files, readme })
    }

    /// The README as it is drawn: a picture that is a file of the repository is shown from a copy of it here.
    pub fn readme_drawn(&self, read: &TrunkRead) -> Option<String> {
        let readme = read.readme.as_ref()?;
        if !readme.is_markdown() {
            return Some(readme.text.clone());
        }
        let mut text = crate::artifact_files::tags::read(&readme.text).into_owned();
        let git = self.trunk_git().ok()?;
        let shown = crate::artifact_files::scan::scan_drawn(&text);
        // From the last on, so that the places of those before it stand.
        for shown in shown.into_iter().take(PICTURES_MOST).rev().filter(|s| s.alone) {
            let path = linked_file(&readme.path, shown.target(&text));
            let copy = path.and_then(|path| copied(&git, &read.at.sha, &path));
            if let Some(copy) = copy {
                crate::artifact_files::scan::put_href(
                    &mut text,
                    shown.href,
                    &format!("file://{}", copy.display()),
                );
            }
        }
        Some(text)
    }
}

/// The text of the file at `path`, or of the one it is a symbolic link to.
fn read_through(git: &Git, sha: &str, path: &str) -> Result<String> {
    let mut path = path.to_string();
    for _ in 0..LINKS_MOST {
        let text = git.show_file(Some(sha), &path)?;
        if !git.is_link(sha, &path)? {
            return Ok(text);
        }
        path =
            linked_file(&path, &text).with_context(|| format!("{path} is a link out of the repository"))?;
    }
    anyhow::bail!("{path} is a link to a link to a link")
}

const LINKS_MOST: usize = 4;
const PICTURES_MOST: usize = 40;
const PICTURE_BYTES: usize = 10 << 20;

/// The picture at `path` as a file here, named by what is in it.
fn copied(git: &Git, sha: &str, path: &str) -> Option<PathBuf> {
    let ending = path.rsplit_once('.')?.1.to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp"].contains(&ending.as_str()) {
        return None;
    }
    let bytes = git.show_bytes(sha, path).ok().filter(|b| b.len() <= PICTURE_BYTES)?;
    let mut hash = std::hash::DefaultHasher::new();
    hash.write(&bytes);
    let folder = crate::brand::cache_dir()?.join("readme");
    let file = folder.join(format!("{:016x}-{}.{ending}", hash.finish(), bytes.len()));
    if !file.is_file() {
        crate::disk::write_whole(&file, &bytes).ok()?;
    }
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_readme_at_the_top_goes_before_one_in_a_folder() {
        let of = |files: &[&str]| readme_of(files).map(str::to_string);
        assert_eq!(of(&["docs/README.md", "README", "readme.md"]).as_deref(), Some("readme.md"));
        assert_eq!(of(&["docs/README.md", "README"]).as_deref(), Some("README"));
        assert_eq!(of(&["docs/README.md", ".github/README.md"]).as_deref(), Some(".github/README.md"));
        assert_eq!(of(&["src/README.md", "README.png"]), None);
    }

    fn session_of(files: &[(&str, &str)], links: &[(&str, &str)]) -> (Session, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        for (path, to) in links {
            std::os::unix::fs::symlink(to, dir.path().join(path)).unwrap();
        }
        let who = ["-c", "user.email=t@example.com", "-c", "user.name=t"];
        for args in [&["init", "-q", "-b", "main"][..], &["add", "."], &["commit", "-qm", "First"]] {
            let git =
                std::process::Command::new("git").arg("-C").arg(dir.path()).args(who).args(args).status();
            assert!(git.unwrap().success());
        }
        let git = Git::open(dir.path()).unwrap();
        let repo = git.repository().unwrap();
        (crate::session::connect::open(Default::default(), repo, Some(git), Vec::new()).unwrap(), dir)
    }

    fn drawn(session: &Session) -> Option<String> {
        session.readme_drawn(&session.read_trunk(session.trunk_at().unwrap()).unwrap())
    }

    #[test]
    fn a_readme_that_is_a_link_says_what_its_file_says() {
        let (session, _dir) = session_of(
            &[("packages/core/README.md", "The core.\n")],
            &[("README.md", "docs.md"), ("docs.md", "packages/core/README.md")],
        );
        assert_eq!(drawn(&session).as_deref(), Some("The core.\n"));
        let (session, _dir) = session_of(&[], &[("README.md", "README.md")]);
        assert_eq!(drawn(&session), None);
        let (session, _dir) = session_of(&[], &[("README.md", "../outside")]);
        assert_eq!(drawn(&session), None);
    }

    #[test]
    fn what_is_no_markdown_and_what_is_code_is_drawn_as_written() {
        let (session, _dir) = session_of(&[("README", "![logo](logo.png)\n<p>\n"), ("logo.png", "x")], &[]);
        assert_eq!(drawn(&session).as_deref(), Some("![logo](logo.png)\n<p>\n"));
        let code = "1. Add this:\n\n    ```\n    ![logo](logo.png)\n    ```\n";
        let (session, _dir) = session_of(&[("README.md", code), ("logo.png", "x")], &[]);
        assert_eq!(drawn(&session).as_deref(), Some(code));
    }

    #[test]
    fn a_link_names_a_file_from_where_it_is_written() {
        let to = |from, link| linked_file(from, link);
        assert_eq!(to("README.md", "docs/a.md#top").as_deref(), Some("docs/a.md"));
        assert_eq!(to("docs/README.md", "../src/a%20b.rs").as_deref(), Some("src/a b.rs"));
        assert_eq!(to("docs/README.md", "./x.png").as_deref(), Some("docs/x.png"));
        assert_eq!(to("docs/README.md", "/x.png").as_deref(), Some("x.png"));
        for out in ["#top", "https://a.b/c", "mailto:a@b.c", "//a.b/c", "../../x", "file:///etc/passwd", ""] {
            assert_eq!(to("docs/README.md", out), None, "{out}");
        }
    }

    proptest! {
        /// The law: whatever a README links to, what is opened for it is inside the repository.
        #[test]
        fn no_link_leaves_the_repository(from in "([a-c]{1,3}/){0,3}README.md", link in "[a-c./%2EF:#]{0,16}") {
            if let Some(path) = linked_file(&from, &link) {
                prop_assert!(!path.is_empty() && !path.starts_with('/'), "{path}");
                prop_assert!(path.split('/').all(|p| !["", ".", ".."].contains(&p)), "{path}");
            }
        }
    }

    #[derive(Debug, Clone)]
    enum Act {
        Write(&'static str, u8),
        Remove(&'static str),
        Commit,
        /// Trunk here goes to origin.
        Push,
        Elsewhere,
    }

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let path = || prop::sample::select(vec!["README.md", "docs/README.md", "src/a.rs", "ü b.txt"]);
        let act = prop_oneof![
            4 => (path(), 0u8..4).prop_map(|(p, n)| Act::Write(p, n)),
            1 => path().prop_map(Act::Remove),
            3 => Just(Act::Commit),
            2 => Just(Act::Push),
            1 => Just(Act::Elsewhere),
        ];
        prop::collection::vec(act, 1..12)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]
        /// The law: the page shows the files and the README origin was last sent, whatever is written, committed or
        /// checked out here since. Without an origin it is trunk here.
        #[test]
        fn the_page_is_what_origin_has(acts in acts(), origin in any::<bool>()) {
            type Files = BTreeMap<String, String>;
            let dir = tempfile::tempdir().unwrap();
            let git = |args: &[&str]| {
                let out = std::process::Command::new("git").arg("-C").arg(dir.path())
                    .args(["-c", "user.email=t@example.com", "-c", "user.name=t"]).args(args).output().unwrap();
                assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            };
            let write = |path: &str, text: &str| {
                let path = dir.path().join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            git(&["init", "-q", "-b", "main"]);
            write("first", "1");
            git(&["add", "."]);
            git(&["commit", "-qm", "First"]);
            let mut here: Files = BTreeMap::from([("first".into(), "1".into())]);
            let mut trunk = here.clone();
            let mut sent = here.clone();
            if origin {
                git(&["remote", "add", "origin", "git@example.invalid:team/repo.git"]);
                git(&["update-ref", "refs/remotes/origin/main", "main"]);
            }
            let mut on_trunk = true;
            for act in &acts {
                match act {
                    Act::Write(path, n) => {
                        write(path, &format!("text {n}\n"));
                        here.insert(path.to_string(), format!("text {n}\n"));
                    }
                    Act::Remove(path) => {
                        let _ = std::fs::remove_file(dir.path().join(path));
                        here.remove(*path);
                    }
                    Act::Commit => {
                        git(&["add", "-A"]);
                        git(&["commit", "-q", "--allow-empty", "-m", "More"]);
                        if on_trunk {
                            trunk = here.clone();
                        }
                    }
                    Act::Push if origin => {
                        git(&["update-ref", "refs/remotes/origin/main", "main"]);
                        sent = trunk.clone();
                    }
                    Act::Push => {}
                    Act::Elsewhere => {
                        git(&["checkout", "-q", "-B", "other"]);
                        on_trunk = false;
                    }
                }
            }
            let git = Git::open(dir.path()).unwrap();
            let repo = git.repository().unwrap();
            let session = crate::session::connect::open(Default::default(), repo, Some(git.clone()), Vec::new());
            let session = session.unwrap();
            let read = session.read_trunk(session.trunk_at().unwrap()).unwrap();
            let shown = if origin { &sent } else { &trunk };
            prop_assert_eq!(read.at.on_origin, origin);
            prop_assert_eq!(&read.files, &shown.keys().cloned().collect::<Vec<_>>());
            for (path, text) in shown {
                prop_assert_eq!(&git.show_file(Some(&read.at.sha), path).unwrap(), text);
            }
            let readme = ["README.md", "docs/README.md"].into_iter().find(|p| shown.contains_key(*p));
            let readme = readme.map(|p| Readme { path: p.into(), text: shown[p].clone() });
            prop_assert_eq!(read.readme, readme);
        }
    }
}
