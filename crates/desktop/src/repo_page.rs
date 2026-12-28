//! What a repository's page is drawn from, made once off the window's thread and shared by the page and by every file
//! opened in it.

use crate::markdown::{Described, Goes};
use crate::page::{FileRow, whole_tree};
use anyhow::Result;
use gpui::SharedString;
use murdock_core::git::Commit;
use murdock_core::session::{Session, TrunkAt, linked_file};
use std::sync::Arc;

pub struct RepoPage {
    pub at: TrunkAt,
    pub commit: Commit,
    pub paths: Arc<Vec<SharedString>>,
    pub tree: Arc<Vec<FileRow>>,
    pub readme: Option<(SharedString, Described)>,
}

/// Before the path of a file of the repository in front, as the target of a link.
const HERE: &str = "file-here:";

/// The file and its line that a link in a README goes to, where it stays in the repository.
pub fn here(target: &str) -> Option<(String, Option<u32>)> {
    let rest = target.strip_prefix(HERE)?;
    Some(match rest.rsplit_once("#L").and_then(|(path, line)| Some((path, line.parse().ok()?))) {
        Some((path, line)) => (path.to_string(), Some(line)),
        None => (rest.to_string(), None),
    })
}

/// An address goes to the browser. A place in the same text, and what is beside the repository on its host, are not
/// shown here.
fn sent_here(from: &str, link: &str) -> Goes {
    let Some(path) = linked_file(from, link) else {
        return if link.contains(':') { Goes::AsWritten } else { Goes::Nowhere };
    };
    let line = link.split_once("#L").map(|(_, n)| n).map(|n| n.split('-').next().unwrap_or(n));
    let line = line.filter(|n| n.parse::<u32>().is_ok()).map_or(String::new(), |n| format!("#L{n}"));
    Goes::To(format!("{HERE}{path}{line}"))
}

impl RepoPage {
    /// Never on the window's thread. Asks no host.
    pub fn read(session: &Session, at: TrunkAt) -> Result<Self> {
        let read = session.read_trunk(at)?;
        let drawn = session.readme_drawn(&read);
        let readme = read.readme.as_ref().zip(drawn).map(|(readme, drawn)| {
            let text = match readme.is_markdown() {
                true => Described::of_file(&drawn, |link| sent_here(&readme.path, link)),
                false => Described::plain(drawn),
            };
            (readme.path.clone().into(), text)
        });
        let paths: Vec<SharedString> = read.files.into_iter().map(Into::into).collect();
        let tree = Arc::new(whole_tree(&paths));
        Ok(Self { at: read.at, commit: read.commit, paths: Arc::new(paths), tree, readme })
    }

    pub fn has(&self, path: &str) -> bool {
        self.paths.binary_search_by(|p| p.as_ref().cmp(path)).is_ok()
    }

    /// The row of a file or a folder in the tree.
    pub fn row_of(&self, path: &str) -> Option<usize> {
        self.tree.iter().position(|row| row.path.as_ref() == path)
    }

    /// Whether `path` is a folder: a README links to those too.
    pub fn is_folder(&self, path: &str) -> bool {
        let inside = format!("{path}/");
        let at = self.paths.partition_point(|p| p.as_ref() < inside.as_str());
        self.paths.get(at).is_some_and(|p| p.starts_with(&inside))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::change::{Change, Outside};

    /// The page of a repository with these files and no README, or `file` of it.
    pub(crate) fn made_up(paths: &[&str], file: Option<&str>) -> Change {
        let sha = "c".repeat(40);
        let paths: Vec<SharedString> = paths.iter().map(|p| SharedString::from(p.to_string())).collect();
        let page = RepoPage {
            at: TrunkAt { branch: "main".into(), sha: sha.clone(), on_origin: true },
            commit: Commit {
                sha,
                author: "Mira".into(),
                date: "2026-12-01T10:00:00Z".into(),
                message: murdock_core::git::CommitMessage { subject: "Shop".into(), body: String::new() },
            },
            tree: Arc::new(whole_tree(&paths)),
            paths: Arc::new(paths),
            readme: None,
        };
        Change::of_repo("shop", Arc::new(page), file.map(|file| Outside::new(None, file, "one\ntwo\n")))
    }

    #[test]
    fn a_link_says_the_file_and_its_line() {
        let to = |link| match sent_here("docs/README.md", link) {
            Goes::To(target) => here(&target),
            _ => None,
        };
        assert_eq!(to("../src/a.rs#L12-L14"), Some(("src/a.rs".into(), Some(12))));
        assert_eq!(to("a.md#top"), Some(("docs/a.md".into(), None)));
        assert_eq!(to("https://a.b/c"), None);
        assert_eq!(here("https://a.b/c"), None);
        let nowhere = |link| matches!(sent_here("docs/README.md", link), Goes::Nowhere);
        assert!(nowhere("#usage") && nowhere("../../issues"));
        assert!(!nowhere("https://a.b/c#usage") && !nowhere("mailto:a@b.c"));
    }
}
