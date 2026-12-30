use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::RepoRef;

use super::layout::{head_branch, is_admin};
use super::parse_remote;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub repo: RepoRef,
    pub path: PathBuf,
    pub worktree: bool,
    pub branch: Option<String>,
}

const HEAVY: [&str; 5] = ["node_modules", "target", "build", "dist", "vendor"];

/// The folders of a home that hold what is no code: looked into only where a person names them. macOS also asks
/// the person about each, and an app that has no window yet waits there for ever.
const PERSONAL: [&str; 8] =
    ["Library", "Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures", "Public"];
/// Folders kept in a cloud, each also with an account's name behind it (`OneDrive - Acme`): reading one can fetch it.
const CLOUDS: [&str; 13] = [
    "Dropbox",
    "OneDrive",
    "Google Drive",
    "GoogleDrive",
    "iCloud",
    "Creative Cloud Files",
    "Box",
    "MEGA",
    "Nextcloud",
    "ownCloud",
    "pCloud",
    "Proton Drive",
    "SynologyDrive",
];

/// Whether `path` is one of those, right in the home.
fn is_personal(path: &Path, home: Option<&Path>) -> bool {
    let (Some(name), true) = (path.file_name(), home.is_some() && path.parent() == home) else {
        return false;
    };
    let name = name.to_string_lossy();
    let of_a_cloud = |cloud: &str| {
        name.strip_prefix(cloud)
            .is_some_and(|more| !more.starts_with(|c: char| c.is_alphanumeric() || c == '-'))
    };
    PERSONAL.contains(&&*name) || CLOUDS.iter().any(|c| of_a_cloud(c))
}

pub fn scan(root: &Path, depth: usize) -> Vec<Checkout> {
    let mut out = Vec::new();
    let mut common_dirs: BTreeMap<PathBuf, RepoRef> = BTreeMap::new();
    if let Some(checkout) = read_checkout(root, &mut common_dirs) {
        out.push(checkout);
    }
    walk_children(root, depth, &mut out, &mut common_dirs);
    out.sort_by(|a, b| {
        (a.repo.full_name(), a.worktree, a.path.clone()).cmp(&(
            b.repo.full_name(),
            b.worktree,
            b.path.clone(),
        ))
    });
    out
}

/// Where a look through a home stops.
#[derive(Debug, Clone)]
pub struct Limits {
    pub depth: usize,
    pub until: std::time::Instant,
    /// The home whose personal folders are not entered.
    pub home: Option<PathBuf>,
    /// Nor are these, which another computer serves (`mounts`).
    pub served: Vec<PathBuf>,
}

impl Limits {
    pub fn of_a_home() -> Self {
        Self {
            depth: 4,
            until: std::time::Instant::now() + std::time::Duration::from_secs(2),
            home: crate::brand::home(),
            served: super::mounts::served(),
        }
    }
}

/// The checkouts in a home. Nearest folders first, so that what a short
/// time leaves out is the deepest. No link is followed, and no hidden, built or personal folder is entered.
pub fn look_through(home: &Path, limits: &Limits) -> Vec<Checkout> {
    let (mut out, mut common_dirs) = (Vec::new(), BTreeMap::new());
    let mut todo = std::collections::VecDeque::from([(home.to_path_buf(), limits.depth)]);
    while let Some((dir, depth)) = todo.pop_front() {
        if std::time::Instant::now() >= limits.until {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            let shut = name.starts_with('.')
                || HEAVY.contains(&&*name)
                || is_personal(&path, limits.home.as_deref());
            if shut || limits.served.contains(&path) || !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            match read_checkout(&path, &mut common_dirs) {
                Some(checkout) => out.push(checkout),
                None if depth > 1 => todo.push_back((path, depth - 1)),
                None => {}
            }
        }
    }
    out
}

pub fn checkouts_of<'a>(all: &'a [Checkout], repo: &RepoRef) -> Vec<&'a Checkout> {
    all.iter().filter(|c| c.repo.same(repo)).collect()
}

/// The checkouts under `root`, at most `depth` folders down; one inside a checkout is its own
/// business. In any order: the caller sorts.
fn walk_children(
    root: &Path,
    depth: usize,
    out: &mut Vec<Checkout>,
    common_dirs: &mut BTreeMap<PathBuf, RepoRef>,
) {
    let home = crate::brand::home();
    let mut todo = vec![(root.to_path_buf(), depth)];
    while let Some((dir, depth)) = todo.pop() {
        if depth == 0 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            if name.starts_with('.') || HEAVY.contains(&name.as_ref()) || is_personal(&path, home.as_deref())
            {
                continue;
            }
            if !path.is_dir() {
                continue;
            }
            match read_checkout(&path, common_dirs) {
                Some(checkout) => out.push(checkout),
                None => todo.push((path, depth - 1)),
            }
        }
    }
}

fn read_checkout(dir: &Path, common_dirs: &mut BTreeMap<PathBuf, RepoRef>) -> Option<Checkout> {
    let (git_dir, worktree) = git_dir_of(dir)?;
    let common = common_dir_of(&git_dir);
    let found = || origin_of(&common).unwrap_or_else(|| RepoRef::local(&common));
    let repo = common_dirs.entry(common.clone()).or_insert_with(found).clone();
    Some(Checkout { repo, path: dir.to_path_buf(), worktree, branch: head_branch(&git_dir) })
}

pub(crate) fn git_dir_of(dir: &Path) -> Option<(PathBuf, bool)> {
    let found = pointed_git_dir(dir)?;
    is_admin(&found.0).then_some(found)
}

fn pointed_git_dir(dir: &Path) -> Option<(PathBuf, bool)> {
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        return Some((dot_git, false));
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let path = text.strip_prefix("gitdir:")?.trim();
    let path = PathBuf::from(path);
    let path = if path.is_absolute() { path } else { dir.join(path) };
    Some((path, true))
}

pub(crate) fn common_dir_of(git_dir: &Path) -> PathBuf {
    let Ok(text) = std::fs::read_to_string(git_dir.join("commondir")) else {
        return git_dir.to_path_buf();
    };
    let rel = PathBuf::from(text.trim());
    let joined = if rel.is_absolute() { rel } else { git_dir.join(rel) };
    joined.canonicalize().unwrap_or(joined)
}

/// The folder git keeps the clone in that has `path`, and where it came from, without what signs in there.
pub fn clone_of(path: &Path) -> Option<(PathBuf, Option<String>)> {
    let (git_dir, _) = path.ancestors().find_map(git_dir_of)?;
    let common = common_dir_of(&git_dir).canonicalize().ok()?;
    let origin = origin_address(&common).map(|url| match url.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            format!("{scheme}://{}/{path}", host.rsplit_once('@').map_or(host, |(_, host)| host))
        }
        None => url,
    });
    Some((common, origin))
}

fn origin_of(common_dir: &Path) -> Option<RepoRef> {
    parse_remote(&origin_address(common_dir)?)
}

/// Where the clone at `path` came from, where that is `repo`'s own address: another says nothing about `repo`.
pub fn origin_at(path: &Path, repo: &RepoRef) -> Option<String> {
    let (git_dir, _) = git_dir_of(path)?;
    origin_address(&common_dir_of(&git_dir)).filter(|url| parse_remote(url).is_some_and(|r| r.same(repo)))
}

fn origin_address(common_dir: &Path) -> Option<String> {
    configured(common_dir, "[remote\"origin\"]", "url")
}

/// The folders that git keeps in `common_dir` may be checked out in: beside it, where a submodule's says, and its
/// worktrees'. Some may be gone, or another repository's by now.
pub fn folders_of(common_dir: &Path) -> Vec<PathBuf> {
    let beside = common_dir.file_name().filter(|name| *name == ".git").and(common_dir.parent());
    // Relative to the folder it is said in.
    let told = configured(common_dir, "[core]", "worktree").map(|at| common_dir.join(at));
    // Each has a file `gitdir` with the path of its `.git`.
    let trees = std::fs::read_dir(common_dir.join("worktrees")).into_iter().flatten().flatten();
    let trees = trees.filter_map(|tree| {
        let git = std::fs::read_to_string(tree.path().join("gitdir")).ok()?;
        Some(tree.path().join(git.trim()).parent()?.to_path_buf())
    });
    let all = beside.map(Path::to_path_buf).into_iter().chain(told).chain(trees);
    all.filter_map(|at| at.canonicalize().ok()).collect()
}

/// What the clone's own settings say, as git writes them.
fn configured(common_dir: &Path, section: &str, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(common_dir.join("config")).ok()?;
    let mut is_in = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            is_in = line.replace(char::is_whitespace, "") == section;
            continue;
        }
        if is_in
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == name
        {
            return Some(value.trim().to_string());
        }
    }
    None
}

pub fn checkout_at(path: &Path) -> Option<Checkout> {
    path.ancestors().find_map(checkout_in)
}

/// The checkout whose folder is `dir` itself.
pub fn checkout_in(dir: &Path) -> Option<Checkout> {
    read_checkout(dir, &mut BTreeMap::new())
}

pub fn itself(path: &Path) -> Option<RepoRef> {
    git_dir_of(path).map(|(git_dir, _)| RepoRef::local(&common_dir_of(&git_dir)))
}

pub fn head_of(dir: &Path) -> Option<String> {
    let (git_dir, _) = git_dir_of(dir)?;
    head_branch(&git_dir)
}

/// The branch checked out at `dir`, also while a rebase of it has HEAD off it.
pub fn branch_at(dir: &Path) -> Option<String> {
    let (git_dir, _) = git_dir_of(dir)?;
    super::layout::rebased_in(&git_dir).or_else(|| head_branch(&git_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn tree(root: &Path) {
        let config = "[remote \"origin\"]\n\turl = git@bitbucket.org:acme/webapp.git\n";
        write(&root.join("webapp/.git/config"), config);
        write(&root.join("webapp/.git/HEAD"), "ref: refs/heads/main\n");
        write(&root.join("webapp/.git/worktrees/wt/HEAD"), "ref: refs/heads/feature/invoice-page\n");
        write(&root.join("webapp/.git/worktrees/wt/commondir"), "../..\n");
        write(
            &root.join("webapp-invoice-page/.git"),
            &format!("gitdir: {}/webapp/.git/worktrees/wt\n", root.display()),
        );
        write(
            &root.join("nested/api/.git/config"),
            "[remote \"origin\"]\n\turl = https://bitbucket.org/acme/api\n",
        );
        write(&root.join("nested/api/.git/HEAD"), "ref: refs/heads/main\n");
        write(&root.join("notes/todo.md"), "not a repository\n");
    }

    #[test]
    fn local_identity_distinguishes_same_names_and_groups_worktrees() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        tree(root);
        std::fs::write(root.join("webapp/.git/config"), "[core]\nrepositoryformatversion = 0\n").unwrap();
        write(&root.join("other/webapp/.git/config"), "[core]\nrepositoryformatversion = 0\n");
        write(&root.join("other/webapp/.git/HEAD"), "ref: refs/heads/main\n");
        let found = scan(root, 3);
        let clone = checkout_at(&root.join("webapp")).unwrap();
        let worktree = checkout_at(&root.join("webapp-invoice-page")).unwrap();
        let other = checkout_at(&root.join("other/webapp")).unwrap();
        assert!(clone.repo.is_local());
        assert!(clone.repo.same(&worktree.repo));
        assert!(!clone.repo.same(&other.repo));
        assert_eq!(checkouts_of(&found, &clone.repo).len(), 2);
        assert!(!checkouts_of(&found, &clone.repo)[0].worktree);
        assert_eq!(clone.repo.full_name(), "Local/webapp");
    }

    #[test]
    fn finds_clones_and_worktrees_under_any_directory_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let found = scan(root, 3);
        let named: Vec<(String, bool, Option<String>)> = found
            .iter()
            .map(|c| {
                (c.path.file_name().unwrap().to_string_lossy().to_string(), c.worktree, c.branch.clone())
            })
            .collect();
        assert_eq!(
            named,
            vec![
                ("api".to_string(), false, Some("main".into())),
                ("webapp".to_string(), false, Some("main".into())),
                ("webapp-invoice-page".to_string(), true, Some("feature/invoice-page".into())),
            ]
        );
        let webapp = RepoRef { provider: None, workspace: "acme".into(), repo: "webapp".into() };
        assert_eq!(checkouts_of(&found, &webapp).len(), 2);
        assert!(!checkouts_of(&found, &webapp)[0].worktree, "the clone comes first");
    }

    #[test]
    fn depth_bounds_the_walk_and_a_checkout_is_not_descended_into() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        tree(root);
        assert_eq!(scan(root, 1).len(), 2, "nested/api is two levels down");
        assert!(scan(root, 0).is_empty());
    }

    #[test]
    fn a_workspace_called_as_a_folder_of_a_macs_home_is_found() {
        let dir = tempfile::tempdir().unwrap();
        for at in ["Library", "acme/Public"] {
            write(&dir.path().join(at).join(".git/HEAD"), "ref: refs/heads/main\n");
            write(&dir.path().join(at).join(".git/config"), "[core]\n");
        }
        assert_eq!(scan(dir.path(), 3).len(), 2);
    }

    /// On a Mac each of the closed ones asks the person for permission, and a served one can hang.
    #[test]
    fn a_home_is_looked_through_without_entering_what_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let clones = [
            "code/api",
            "work/acme/web",
            "a/b/c/deep",
            "a/b/c/d/deeper",
            "Documents/letters",
            "Library/x/y",
            ".cache/hidden",
            "code/node_modules/dep",
            "nas/far",
            "code/api/inside",
        ];
        for at in clones {
            write(
                &home.join(at).join(".git/config"),
                &format!("[remote \"origin\"]\nurl = https://github.com/o/{}\n", at.replace('/', "-")),
            );
            write(&home.join(at).join(".git/HEAD"), "ref: refs/heads/main\n");
        }
        std::os::unix::fs::symlink(home.join("Documents"), home.join("papers")).unwrap();
        let limits =
            Limits { home: Some(home.to_path_buf()), served: vec![home.join("nas")], ..Limits::of_a_home() };
        let names = |limits: &Limits| {
            let mut names: Vec<String> =
                look_through(home, limits).iter().map(|c| c.repo.repo.clone()).collect();
            names.sort();
            names
        };
        assert_eq!(names(&limits), ["a-b-c-deep", "code-api", "work-acme-web"]);
        let none = Limits { until: std::time::Instant::now(), ..limits };
        assert!(names(&none).is_empty());
    }

    #[test]
    fn a_root_that_is_a_checkout_is_still_walked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        tree(root);
        write(&root.join(".git/config"), "[core]\nrepositoryformatversion = 0\n");
        write(&root.join(".git/HEAD"), "ref: refs/heads/main\n");
        let found = scan(root, 3);
        assert_eq!(found.len(), 4, "the root and the three checkouts under it");
        assert!(found.iter().any(|c| c.path == root && c.repo.is_local()));
        assert!(found.iter().any(|c| c.path == root.join("nested/api")));
    }

    #[test]
    fn a_path_finds_the_checkout_above_it_without_a_walk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        tree(root);
        write(&root.join("webapp-invoice-page/src/app.rs"), "");
        let found = checkout_at(&root.join("webapp-invoice-page/src/app.rs")).unwrap();
        assert_eq!(found.path, root.join("webapp-invoice-page"));
        assert!(found.worktree);
        assert_eq!(found.branch.as_deref(), Some("feature/invoice-page"));
        assert_eq!(checkout_at(&root.join("nested/api")).unwrap().repo.repo, "api");
        assert!(checkout_at(&root.join("notes")).is_none(), "no checkout above a plain directory");
        std::fs::create_dir(root.join("notes/.git")).unwrap();
        write(&root.join("gone/.git"), "gitdir: /nowhere/.git/worktrees/gone\n");
        for empty in ["notes", "gone"] {
            assert!(checkout_at(&root.join(empty)).is_none(), "{empty} has no repository behind it");
        }
    }
}
