//! Where a repository keeps its refs, HEAD and reflogs, which no other file knows (`tests/git_door.rs`): as files
//! in the admin folder, or in tables only git reads (`git init --ref-format=reftable`). A checkout's HEAD, with its
//! reflog, is kept in its own admin folder either way, and every other ref in the one all checkouts share.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use anyhow::Result;

use super::{Arg, args, not_a_rev, output_at, scan};

/// Whether git would take the folder for a repository's own: the file is there either way.
pub(crate) fn is_admin(dir: &Path) -> bool {
    dir.join("HEAD").is_file()
}

/// Every write to the tables replaces this list with one that names other files.
const LIST: &str = "reftable/tables.list";
/// Tables do not give the id before the oldest entry.
pub(super) const UNKNOWN: &str = "?";

/// git goes by the repository's own configuration; the folder is there first, so most repositories are told
/// without a read.
fn in_tables(common: &Path) -> bool {
    common.join("reftable").is_dir()
        && std::fs::read_to_string(common.join("config")).is_ok_and(|text| says_tables(&text))
}

fn says_tables(config: &str) -> bool {
    let mut inside = false;
    let mut format = String::new();
    for line in config.lines().map(|l| l.trim().to_ascii_lowercase()) {
        if line.starts_with('[') {
            inside = line.starts_with("[extensions]");
        } else if inside
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "refstorage"
        {
            format = value.trim().trim_matches('"').to_string();
        }
    }
    format == "reftable"
}

fn home<'a>(git_dir: &'a Path, common: &'a Path, name: &str) -> &'a Path {
    if name == "HEAD" { git_dir } else { common }
}

fn modified(path: PathBuf) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// What git said of some tables, by their folder and the question, with the list it said it of. The list itself is
/// compared and not its time: two writes can share a tick of the file system's clock.
type Said = HashMap<(PathBuf, String), (String, Option<String>)>;
static SAID: LazyLock<Mutex<Said>> = LazyLock::new(Default::default);

/// `ask` runs when the tables in `home` have changed since it last did. It says `None` when git could not answer,
/// and then it is asked again.
fn remembered(home: &Path, what: &str, ask: impl FnOnce() -> Option<Option<String>>) -> Option<String> {
    // Before git is asked: a write in between is then seen as one that came after.
    let list = std::fs::read_to_string(home.join(LIST)).ok();
    let key = (home.to_path_buf(), what.to_string());
    if let Some((of, said)) = SAID.lock().unwrap_or_else(|e| e.into_inner()).get(&key)
        && Some(of) == list.as_ref()
    {
        return said.clone();
    }
    let said = ask()?;
    if let Some(list) = list {
        SAID.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (list, said.clone()));
    }
    said
}

/// The ref that `name` (`HEAD`, `refs/remotes/origin/HEAD`) stands for. None when it is no symbolic ref.
pub(super) fn symref(git_dir: &Path, common: &Path, name: &str) -> Option<String> {
    let home = home(git_dir, common, name);
    if !in_tables(common) {
        // git never packs a symbolic ref.
        let text = std::fs::read_to_string(home.join(name)).ok()?;
        return Some(text.trim().strip_prefix("ref: ")?.trim().to_string());
    }
    remembered(home, name, || asked(git_dir, &args!["symbolic-ref", "-q", not_a_rev(name)]))
}

/// What git says there, that there is none, or neither: it could not say.
fn asked(git_dir: &Path, words: &[Arg]) -> Option<Option<String>> {
    let out = output_at(git_dir, words).ok()?;
    match out.status.code() {
        Some(0) => Some(Some(String::from_utf8_lossy(&out.stdout).trim().to_string())),
        Some(1) => Some(None),
        _ => None,
    }
}

pub(crate) fn head_branch(git_dir: &Path) -> Option<String> {
    let head = symref(git_dir, &scan::common_dir_of(git_dir), "HEAD")?;
    Some(head.strip_prefix("refs/heads/")?.to_string())
}

/// The commit of a branch whose ref is a file of its own: no process, and no answer for any other.
pub(crate) fn loose_tip(common: &Path, branch: &str) -> Option<String> {
    let text = std::fs::read_to_string(common.join("refs/heads").join(branch)).ok()?;
    let sha = text.trim();
    super::is_full_id(sha).then(|| sha.to_string())
}

/// The branch whose rebase stopped in the checkout of this git folder.
pub(super) fn rebased_in(git_dir: &Path) -> Option<String> {
    ["rebase-merge", "rebase-apply"].iter().find_map(|d| {
        let head = std::fs::read_to_string(git_dir.join(d).join("head-name")).ok()?;
        Some(head.trim().strip_prefix("refs/heads/")?.to_string())
    })
}

pub(super) fn cherry_picking(git_dir: &Path, common: &Path) -> bool {
    if !in_tables(common) {
        return git_dir.join("CHERRY_PICK_HEAD").exists();
    }
    let head = remembered(git_dir, "CHERRY_PICK_HEAD", || {
        asked(git_dir, &args!["rev-parse", "-q", "--verify", "CHERRY_PICK_HEAD"])
    });
    head.is_some()
}

/// Two that are equal are of the same refs.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct RefStamp {
    times: Vec<(PathBuf, SystemTime)>,
    list: Option<String>,
}

pub(super) fn ref_stamp(common: &Path) -> RefStamp {
    let mut times = Vec::new();
    let mut stamp = |p: PathBuf| {
        if let Some(m) = modified(p.clone()) {
            times.push((p, m));
        }
    };
    stamp(common.join("config"));
    if in_tables(common) {
        return RefStamp { times, list: std::fs::read_to_string(common.join(LIST)).ok() };
    }
    stamp(common.join("packed-refs"));
    let mut dirs = vec![
        common.join("refs/heads"),
        common.join("refs/remotes/origin"),
        common.join("refs").join(crate::brand::ID),
    ];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        stamp(dir.clone());
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(e.path());
            }
        }
    }
    RefStamp { times, list: None }
}

/// When a ref of the remote's moved. Tables hold every ref in one list, so there any ref that moved may be one.
pub(super) fn remotes_moved(common: &Path) -> Option<SystemTime> {
    match in_tables(common) {
        true => modified(common.join(LIST)),
        false => newest_dir(&common.join("refs").join("remotes")),
    }
}

/// The times that move when HEAD, a branch or Murdock's own ref does, here or in a linked worktree.
pub(super) fn local_moved(git_dir: &Path, common: &Path) -> Vec<Option<SystemTime>> {
    let worktrees = worktree_heads_moved(common);
    if in_tables(common) {
        return vec![modified(git_dir.join(LIST)), modified(common.join(LIST)), worktrees];
    }
    vec![
        modified(git_dir.join("HEAD")),
        modified(git_dir.join("logs/HEAD")),
        modified(common.join("packed-refs")),
        newest_dir(&common.join("refs/heads")),
        modified(common.join(crate::brand::DATA_REF)),
        worktrees,
    ]
}

/// When HEAD last moved in any checkout: a commit, a checkout, a reset. Starts no git. A main checkout's HEAD is in
/// the same tables as every other ref, so there this is what `look_at_work` last read.
pub fn worked_at(git_dir: &Path, common: &Path) -> Option<SystemTime> {
    let here = if !in_tables(common) {
        modified(git_dir.join("logs/HEAD")).max(modified(common.join("logs/HEAD")))
    } else {
        let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        said.get(&(common.to_path_buf(), WORK.to_string())).and_then(|(_, at)| seconds(at.as_deref()?))
    };
    here.max(worktree_heads_moved(common))
}

const WORK: &str = "when HEAD moved";

/// For `worked_at`: reads what only git can tell, once a change. Not for the window's own thread.
pub fn look_at_work(common: &Path) {
    if in_tables(common) {
        remembered(common, WORK, || {
            let newest = args!["log", "-g", "-1", "--date=raw", "--format=%gD", "HEAD", "--"];
            let out = output_at(common, &newest).ok()?;
            let said = String::from_utf8_lossy(&out.stdout);
            Some(said.split_once("@{").and_then(|(_, at)| Some(at.split(' ').next()?.to_string())))
        });
    }
}

fn seconds(said: &str) -> Option<SystemTime> {
    SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(said.parse().ok()?))
}

// A linked worktree's own log, or its own tables, which hold little but its HEAD.
fn worktree_heads_moved(common: &Path) -> Option<SystemTime> {
    let file = if in_tables(common) { LIST } else { "logs/HEAD" };
    let entries = std::fs::read_dir(common.join("worktrees")).ok()?;
    entries.flatten().filter_map(|e| modified(e.path().join(file))).max()
}

// git writes a ref by renaming a lock file into its folder, so the folder's time moves with every ref in it.
fn newest_dir(dir: &Path) -> Option<SystemTime> {
    let mut newest = None;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(dir) = todo.pop() {
        newest = newest.max(modified(dir.clone()));
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(entry.path());
            }
        }
    }
    newest
}

/// The text of `name`'s reflog, as its file has it: `OLD NEW WHO TIME ZONE<tab>MESSAGE`, oldest first.
pub(crate) fn reflog(git_dir: &Path, name: &str) -> Option<String> {
    let common = scan::common_dir_of(git_dir);
    if in_tables(&common) {
        return reflogs_in_tables(git_dir, &[name]).remove(name);
    }
    let text = std::fs::read(home(git_dir, &common, name).join("logs").join(name)).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

fn reflogs_in_tables(git_dir: &Path, names: &[impl AsRef<str>]) -> BTreeMap<String, String> {
    if names.is_empty() {
        return BTreeMap::new();
    }
    let mut args = args!["log", "-g", "--date=raw", "--format=%H%x00%gD%x00%gs"].to_vec();
    args.extend(names.iter().map(|n| not_a_rev(n.as_ref())));
    args.extend(args!["--"]);
    let Ok(out) = output_at(git_dir, &args) else { return BTreeMap::new() };
    let out = String::from_utf8_lossy(&out.stdout);
    let mut entries: BTreeMap<&str, Vec<(&str, &str, &str)>> = BTreeMap::new();
    for line in out.lines() {
        let mut parts = line.splitn(3, '\0');
        let (Some(new), Some(at), Some(said)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Some((name, when)) = at.strip_suffix('}').and_then(|a| a.rsplit_once("@{")) else { continue };
        entries.entry(name).or_default().push((new, when, said));
    }
    let text = |newest_first: Vec<(&str, &str, &str)>| {
        let mut old = UNKNOWN;
        let mut text = String::new();
        for (new, when, said) in newest_first.into_iter().rev() {
            text.push_str(&format!("{old} {new} - <-> {when}\t{said}\n"));
            old = new;
        }
        text
    };
    entries.into_iter().map(|(name, e)| (name.to_string(), text(e))).collect()
}

/// Writes the reflogs of `names` into the admin folder `to`, of a repository that keeps files.
pub(super) fn copy_reflogs(common: &Path, to: &Path, names: &[String]) -> Result<()> {
    if in_tables(common) {
        for (name, text) in reflogs_in_tables(common, names) {
            let file = to.join("logs").join(name);
            std::fs::create_dir_all(file.parent().expect("a ref is in a folder"))?;
            let nothing = "0".repeat(text.split(' ').nth(1).map_or(40, str::len));
            std::fs::write(file, text.replacen(UNKNOWN, &nothing, 1))?;
        }
        return Ok(());
    }
    let (from, to) = (common.join("logs/refs"), to.join("logs/refs"));
    if from.is_dir() {
        super::copy::copy_dir(&from.join("heads"), &to.join("heads"))?;
        super::copy::copy_dir(&from.join("remotes/origin"), &to.join("remotes/origin"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::says_tables;

    #[test]
    fn the_repositorys_own_configuration_says_how_it_keeps_refs() {
        for yes in [
            "[extensions]\n\trefstorage = reftable\n",
            "[core]\n\ta = b\n[Extensions]\nrefStorage=\"reftable\"\n",
        ] {
            assert!(says_tables(yes), "{yes}");
        }
        for no in ["", "[extensions]\n\trefstorage = files\n", "[core]\n\trefstorage = reftable\n"] {
            assert!(!says_tables(no), "{no}");
        }
    }
}
