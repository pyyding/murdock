use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Result, ensure};

use super::{Git, args, layout, not_a_rev};

/// Git writes files one by one unless told otherwise. More threads than this took longer (24 of them, 20,000 files).
const WORKERS: &str = "checkout.workers=8";

pub struct Copy {
    pub git: Git,
    dir: PathBuf,
    places: Vec<(PathBuf, PathBuf)>,
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Copy {
    pub fn named(&self, line: &str) -> String {
        self.places.iter().fold(line.to_string(), |l, (copy, real)| {
            l.replace(&copy.display().to_string(), &real.display().to_string())
        })
    }
}

impl Git {
    pub fn copy(&self, branches: &[&str]) -> Result<Copy> {
        static NTH: AtomicU32 = AtomicU32::new(0);
        let nth = NTH.fetch_add(1, Ordering::Relaxed);
        let name = crate::brand::temp_name(&format!("copy-{}-{nth}", std::process::id()));
        let dir = std::env::temp_dir().canonicalize()?.join(name);
        std::fs::create_dir(&dir)?;
        let (work, bare) = (dir.join("checkout"), dir.join("origin.git"));
        let mut copy = Copy {
            git: self.clone(),
            dir: dir.clone(),
            places: vec![(work.clone(), self.root().to_path_buf())],
        };

        let on_origin = match self.has_origin()? {
            true => self.remote_heads("origin", branches)?,
            false => HashMap::new(),
        };
        if !on_origin.is_empty() {
            let how = args!["fetch", "--quiet", "--no-write-fetch-head", "--no-tags", "--refmap=", "origin"];
            let mut args = how.to_vec();
            args.extend(on_origin.keys().map(|b| not_a_rev(format!("refs/heads/{b}"))));
            self.run(&args)?;
        }

        let path = |p: &Path| p.display().to_string();
        // Reflogs are written into the copy below, which only a repository that keeps files lets one do.
        let files = [("GIT_DEFAULT_REF_FORMAT", "files")];
        let ids = not_a_rev(format!("--object-format={}", self.object_format()?));
        self.exec(&args!["init", "--quiet", "--bare", ids.clone(), not_a_rev(path(&bare))], &files, None)?;
        self.exec(&args!["init", "--quiet", ids, not_a_rev(path(&work))], &files, None)?;
        let common = self.git_common_dir().canonicalize()?;
        for admin in [bare.clone(), work.join(".git")] {
            std::fs::write(
                admin.join("objects/info/alternates"),
                format!("{}\n", path(&common.join("objects"))),
            )?;
        }
        let heads = on_origin.iter().map(|(b, sha)| (format!("refs/heads/{b}"), sha.clone()));
        self.make_refs(&bare, heads)?;

        let git = Git::open(&work)?;
        for key in ["user.name", "user.email"].map(not_a_rev) {
            if let Ok(value) = self.run(&args!["config", "--get", key.clone()]) {
                git.run(&args!["config", key, not_a_rev(value)])?;
            }
        }
        git.run(&args!["config", "core.hooksPath", not_a_rev(path(&dir.join("no-hooks")))])?;
        git.run(&args!["config", "commit.gpgSign", "false"])?;
        let refs = self.refs_now()?;
        let names: Vec<String> = refs.keys().cloned().collect();
        self.make_refs(&work.join(".git"), refs)?;
        layout::copy_reflogs(&common, &work.join(".git"), &names)?;
        if self.has_origin()? {
            git.run(&args!["remote", "add", "origin", not_a_rev(path(&bare))])?;
            let to = git.run(&args!["remote", "get-url", "--push", "origin"])?;
            ensure!(to == path(&bare), "the copy's origin reads as {to}, not the copy beside it");
            // One that follows its own there, and is not there any more, was deleted.
            let up =
                self.run(&args!["for-each-ref", "--format=%(refname:lstrip=2) %(upstream)", "refs/heads"])?;
            let follows = up.lines().filter_map(|l| {
                let (b, up) = l.split_once(' ')?;
                let name = b.replace('"', "\\\"");
                (up == super::on_origin(b)).then(|| {
                    format!("[branch \"{name}\"]\n\tremote = origin\n\tmerge = \"refs/heads/{name}\"\n")
                })
            });
            let config = std::fs::OpenOptions::new().append(true).open(work.join(".git/config"));
            config?.write_all(follows.collect::<String>().as_bytes())?;
            if let Ok(head) = self.run(&args!["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]) {
                git.run(&args!["symbolic-ref", "refs/remotes/origin/HEAD", not_a_rev(head)])?;
            }
        }
        let at = git.rev(&self.rev_parse("HEAD")?)?;
        git.run(&args!["-c", WORKERS, "checkout", "--quiet", "--force", "--detach", at])?;
        if let Ok(on) = self.current_branch() {
            git.point_head_at(&on)?;
        }
        let mut revs: Vec<String> = on_origin.values().cloned().collect();
        revs.extend(branches.iter().filter(|b| self.branch_exists(b)).map(|b| format!("refs/heads/{b}")));
        let exclude = self.git_common_dir().join("info/exclude");
        if exclude.is_file() {
            std::fs::create_dir_all(work.join(".git/info"))?;
            std::fs::copy(&exclude, work.join(".git/info/exclude"))?;
        }
        uncommitted_like(self, &work, &revs)?;
        for (i, b) in branches.iter().enumerate() {
            let Some(real) = self.holder_of(b)? else { continue };
            let at = dir.join(format!("worktree-{i}"));
            let mut args = args!["-c", WORKERS, "worktree", "add", "--quiet", "--force", "--detach"].to_vec();
            args.extend(args![not_a_rev(path(&at)), git.rev(&format!("refs/heads/{b}"))?]);
            git.run(&args)?;
            Git::open(&at)?.point_head_at(b)?;
            match Git::open(&real) {
                Ok(there) => uncommitted_like(&there, &at, &revs)?,
                Err(_) => all_changed(&git, &at),
            }
            copy.places.push((at, real));
        }
        copy.git = Git::open(&work)?;
        Ok(copy)
    }

    fn make_refs(&self, admin: &Path, refs: impl IntoIterator<Item = (String, String)>) -> Result<()> {
        let lines: String = refs.into_iter().map(|(name, sha)| format!("create {name} {sha}\n")).collect();
        self.run_with_stdin(
            &args!["--git-dir", not_a_rev(admin.display().to_string()), "update-ref", "--stdin"],
            &lines,
        )?;
        Ok(())
    }
}

fn all_changed(git: &Git, worktree: &Path) {
    drop(git.run(&args!["-C", not_a_rev(worktree.display().to_string()), "rm", "-q", "--cached", "-r", "."]));
}

fn uncommitted_like(real: &Git, to: &Path, revs: &[String]) -> Result<()> {
    let copy = Git::open(to)?;
    let entries = real.status(&args!["--no-renames", "--untracked-files=all"])?;
    let entries: Vec<(char, String)> =
        entries.into_iter().filter_map(|(xy, p)| Some((xy.chars().next()?, p))).collect();
    let index = real.names(&args!["ls-files", "-s", "-v"])?;
    let index: Vec<(char, &str, &str)> = index
        .iter()
        .filter_map(|l| {
            let (tagged, path) = l.split_once('\t')?;
            Some((tagged.chars().next()?, tagged.get(2..)?, path))
        })
        .collect();
    let mut index_info: HashMap<&str, String> = HashMap::new();
    for (_, info, p) in &index {
        index_info.entry(p).or_default().push_str(&format!("{info}\t{p}\0"));
    }
    let revs: Vec<&str> = revs.iter().map(String::as_str).collect();
    let mut paths: Vec<String> = entries.iter().map(|(_, p)| p.clone()).collect();
    paths.extend(real.in_the_way("HEAD", &revs)?);
    paths.sort();
    paths.dedup();
    for p in &paths {
        place(real.root(), to, p, index_info.contains_key(p.trim_end_matches('/')))?;
    }
    let mut marked: HashMap<&str, Vec<&str>> = HashMap::new();
    for (tag, _, p) in &index {
        let mark = match tag {
            'S' => "--skip-worktree",
            t if t.is_ascii_lowercase() => "--assume-unchanged",
            _ => continue,
        };
        place(real.root(), to, p, true)?;
        marked.entry(mark).or_default().push(p);
    }
    let (mut info, mut gone) = (String::new(), Vec::new());
    for (x, p) in entries.iter().filter(|(x, _)| *x != ' ' && *x != '?') {
        match (x, index_info.get(p.as_str())) {
            ('D', _) | (_, None) => gone.push(p.as_str()),
            (_, Some(entry)) => info.push_str(entry),
        }
    }
    if !info.is_empty() {
        copy.run_with_stdin(&args!["update-index", "-z", "--index-info"], &info)?;
    }
    let mut calls: Vec<(&str, Vec<&str>)> = marked.into_iter().collect();
    calls.push(("--force-remove", gone));
    for (flag, paths) in calls.into_iter().filter(|(_, p)| !p.is_empty()) {
        let paths: String = paths.into_iter().map(|p| format!("{p}\0")).collect();
        copy.run_with_stdin(&args!["update-index", flag, "-z", "--stdin"], &paths)?;
    }
    Ok(())
}

fn place(real: &Path, copy: &Path, rel: &str, tracked: bool) -> Result<()> {
    let rel = rel.trim_end_matches('/');
    let parts: Vec<&str> = rel.split('/').collect();
    let mut at = copy.to_path_buf();
    for part in &parts[..parts.len() - 1] {
        at.push(part);
        match at.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                std::fs::remove_file(&at)?;
                std::fs::create_dir(&at)?;
            }
            Err(_) => std::fs::create_dir(&at)?,
        }
    }
    at.push(parts[parts.len() - 1]);
    match at.symlink_metadata() {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(&at)?,
        Ok(_) => std::fs::remove_file(&at)?,
        Err(_) => {}
    }
    let from = real.join(rel);
    let Ok(meta) = from.symlink_metadata() else { return Ok(()) };
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(&from)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &at)?;
        #[cfg(not(unix))]
        std::fs::write(&at, target.to_string_lossy().as_bytes())?;
    } else if meta.is_dir() {
        std::fs::create_dir(&at)?;
    } else if tracked {
        std::fs::copy(&from, &at)?;
    } else {
        std::fs::write(&at, b"")?;
    }
    Ok(())
}

pub(super) fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    let mut todo = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((from, to)) = todo.pop() {
        std::fs::create_dir_all(&to)?;
        for entry in std::fs::read_dir(&from)? {
            let entry = entry?;
            let to = to.join(entry.file_name());
            match entry.file_type()?.is_dir() {
                true => todo.push((entry.path(), to)),
                false => drop(std::fs::copy(entry.path(), to)?),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::sh;
    use super::*;
    use std::process::Command;

    #[cfg(unix)]
    #[test]
    fn a_copy_takes_links_folders_and_staged_work_and_writes_nothing_outside() {
        let tmp = tempfile::tempdir().unwrap();
        let (work, outside) = (tmp.path().join("work"), tmp.path().join("outside.txt"));
        std::fs::write(&outside, "not the repository's\n").unwrap();
        std::fs::create_dir(&work).unwrap();
        sh(&work, &["init", "-q", "-b", "main"]);
        std::os::unix::fs::symlink(&outside, work.join("link")).unwrap();
        std::os::unix::fs::symlink(&outside, work.join("kept")).unwrap();
        std::fs::write(work.join("was-a-file"), "x\n").unwrap();
        std::fs::write(work.join("both.txt"), "one\n").unwrap();
        sh(&work, &["add", "."]);
        sh(&work, &["commit", "-q", "-m", "init"]);

        std::fs::remove_file(work.join("link")).unwrap();
        std::fs::write(work.join("link"), "mine\n").unwrap();
        std::fs::remove_file(work.join("was-a-file")).unwrap();
        std::fs::create_dir(work.join("was-a-file")).unwrap();
        std::fs::write(work.join("was-a-file/inside"), "y\n").unwrap();
        std::fs::create_dir(work.join("nested")).unwrap();
        sh(&work.join("nested"), &["init", "-q"]);
        std::fs::write(work.join("both.txt"), "staged\n").unwrap();
        sh(&work, &["add", "both.txt"]);
        std::fs::write(work.join("both.txt"), "staged\nand more\n").unwrap();

        let real = Git::open(&work).unwrap();
        let copy = real.copy(&["main"]).unwrap();
        let at = copy.git.root().to_path_buf();
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "not the repository's\n");
        assert_eq!(std::fs::read_to_string(at.join("link")).unwrap(), "mine\n");
        assert!(!at.join("link").symlink_metadata().unwrap().file_type().is_symlink());
        assert!(at.join("kept").symlink_metadata().unwrap().file_type().is_symlink(), "a link stays a link");
        assert!(at.join("was-a-file").is_dir() && at.join("nested").is_dir());
        let status = |dir: &Path| {
            let out =
                Command::new("git").arg("-C").arg(dir).args(["status", "--porcelain"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).lines().find(|l| l.ends_with("both.txt")).map(str::to_string)
        };
        assert_eq!(status(&at), Some("MM both.txt".into()), "staged, with more on top");
        assert_eq!(status(&work), Some("MM both.txt".into()), "the real one is as it was");
    }

    /// Git takes more than one worker from 100 files on. The settings of whoever runs it are left as they were.
    #[cfg(unix)]
    #[test]
    fn a_copy_of_many_files_is_the_same_and_writes_no_setting() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let tmp = tempfile::tempdir().unwrap();
        let (work, linked) = (tmp.path().join("work"), tmp.path().join("linked"));
        std::fs::create_dir(&work).unwrap();
        sh(&work, &["init", "-q", "-b", "main"]);
        sh(&work, &["config", "checkout.workers", "1"]);
        std::fs::write(work.join(".gitattributes"), "*.crlf text eol=crlf\n").unwrap();
        for n in 0..300 {
            let dir = work.join(format!("d{}", n % 7));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(if n % 5 == 0 { format!("{n}.crlf") } else { n.to_string() });
            std::fs::write(&file, format!("{n}\r\n").repeat(n)).unwrap();
            // not started: files to check out
            let mode = PermissionsExt::from_mode(if n % 3 == 0 { 0o755 } else { 0o644 });
            std::fs::set_permissions(&file, mode).unwrap();
        }
        symlink("d1/1", work.join("link")).unwrap();
        sh(&work, &["add", "."]);
        sh(&work, &["commit", "-q", "-m", "init"]);
        sh(&work, &["worktree", "add", "-q", "-b", "other", linked.to_str().unwrap()]);

        fn files(root: &Path, at: &Path, out: &mut std::collections::BTreeMap<PathBuf, (u32, Vec<u8>)>) {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                let meta = path.symlink_metadata().unwrap();
                if path.file_name().unwrap() == ".git" {
                    continue;
                }
                let holds = match meta.file_type() {
                    t if t.is_dir() => {
                        files(root, &path, out);
                        continue;
                    }
                    t if t.is_symlink() => {
                        std::fs::read_link(&path).unwrap().into_os_string().into_encoded_bytes()
                    }
                    _ => std::fs::read(&path).unwrap(),
                };
                let runs = meta.permissions().mode() & 0o111;
                out.insert(path.strip_prefix(root).unwrap().into(), (runs, holds));
            }
        }
        let of = |root: &Path| {
            let mut out = Default::default();
            files(root, root, &mut out);
            out
        };
        let config = || std::fs::read_to_string(work.join(".git/config")).unwrap();
        let before = config();
        let copy = Git::open(&work).unwrap().copy(&["main", "other"]).unwrap();
        assert_eq!(copy.places.len(), 2, "one for the worktree too");
        for (at, real) in &copy.places {
            assert_eq!(of(at).len(), 302);
            assert!(of(at) == of(real), "{} is not as {}", at.display(), real.display());
            assert_eq!(Git::open(at).unwrap().status(&args![]).unwrap(), []);
        }
        assert_eq!(config(), before);
    }

    /// A window takes a change of that file for a fetch of somebody else's (`repo_stamp`).
    #[test]
    fn a_copy_leaves_the_file_of_the_last_fetch_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let (origin, work) = (tmp.path().join("origin.git"), tmp.path().join("work"));
        std::fs::create_dir(&work).unwrap();
        sh(tmp.path(), &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        sh(&work, &["init", "-q", "-b", "main"]);
        sh(&work, &["commit", "-q", "--allow-empty", "-m", "init"]);
        sh(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
        sh(&work, &["push", "-q", "origin", "main"]);
        let copy = Git::open(&work).unwrap().copy(&["main"]).unwrap();
        assert!(copy.git.remote_tip("origin", "main").is_some());
        assert!(!work.join(".git/FETCH_HEAD").exists());
    }
}
