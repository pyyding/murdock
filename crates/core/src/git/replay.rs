use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, bail, ensure};

use super::moved::Files;
use super::{Git, Unfinished, args, identity, layout, literal, not_a_rev, rev::Arg};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub commit: String,
    pub subject: String,
    pub onto: String,
    pub files: Vec<String>,
    pub tree: String,
}

impl Clash {
    /// The commit by its title, as a sentence says it, or by its number where it has none.
    pub(crate) fn title(&self) -> String {
        match self.subject.trim() {
            "" => self.commit.chars().take(12).collect(),
            title => crate::text::in_quotes(title),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replay {
    Done(String),
    Conflict(Clash),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub branch: String,
    pub from: String,
    pub to: String,
}

impl Git {
    pub fn replay(&self, onto: &str, old_base: &str, branch: &str) -> Result<Replay> {
        let commits = self.run(&args![
            "rev-list",
            "--reverse",
            "--no-merges",
            "--topo-order",
            self.range(old_base, branch)?,
        ])?;
        let commits: Vec<String> = commits.lines().filter(|l| !l.is_empty()).map(str::to_string).collect();
        Ok(self.put_on(&self.rev_parse(onto)?, &commits, false)?.0)
    }

    /// `commits` on top of `onto`, oldest first, and those of them that are left out as it has their change. With
    /// `empties` one that changed nothing to begin with is kept.
    pub(crate) fn put_on(
        &self,
        onto: &str,
        commits: &[String],
        empties: bool,
    ) -> Result<(Replay, Vec<String>)> {
        let (mut at, mut left_out) = (onto.to_string(), Vec::new());
        for commit in commits {
            let parent = format!("{commit}^");
            match self.pick(&at, &parent, commit)? {
                Ok(tree)
                    if tree == self.tree_of(&at)?
                        && !(empties && self.tree_of(commit)? == self.tree_of(&parent)?) =>
                {
                    left_out.push(commit.clone());
                }
                Ok(tree) => at = self.recommit(commit, &tree, &at)?,
                Err((tree, files)) => {
                    let clash = Clash {
                        commit: commit.to_string(),
                        subject: self.run(&args!["log", "-1", "--format=%s", not_a_rev(commit)])?,
                        onto: at,
                        files,
                        tree,
                    };
                    return Ok((Replay::Conflict(clash), left_out));
                }
            }
        }
        Ok((Replay::Done(at), left_out))
    }

    /// Whether `commit`, which has one parent, would change nothing on `tip`.
    pub(super) fn adds_nothing(&self, commit: &str, tip: &str) -> Result<bool> {
        Ok(match self.pick(tip, &format!("{commit}^"), commit)? {
            Ok(tree) => tree == self.tree_of(tip)?,
            Err(_) => false,
        })
    }

    pub(crate) fn squash_onto(&self, onto: &str, branch: &str) -> Result<Option<String>> {
        self.squash_tree(onto, branch)?.map(|tree| self.recommit(branch, &tree, onto)).transpose()
    }

    /// The files of the two merged, unless they conflict.
    pub(crate) fn squash_tree(&self, onto: &str, branch: &str) -> Result<Option<String>> {
        let out = self
            .output(&args!["merge-tree", "--write-tree", self.rev(onto)?, self.rev(branch)?])
            .with_context(|| format!("squashing {branch} onto {onto} in memory"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let tree = text.lines().next().unwrap_or_default();
        match out.status.code() {
            Some(0) => Ok(Some(tree.to_string())),
            Some(1) if !tree.is_empty() => Ok(None),
            _ => bail!(
                "git merge-tree {onto} {branch} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        }
    }

    pub(crate) fn squash_drops(&self, onto: &str, under: &str, branch: &str) -> Result<bool> {
        if !self.is_ancestor(under, branch) {
            return Ok(false);
        }
        let Some(host) = self.squash_tree(onto, branch)? else { return Ok(false) };
        Ok(match self.pick(onto, under, branch)? {
            Ok(meant) => meant != host,
            Err(_) => true,
        })
    }

    /// `git merge-tree` of the two with `base` as what they have in common.
    pub(super) fn merge_from(&self, base: &str, ours: &str, theirs: &str, says: &[Arg]) -> Result<Output> {
        let merge = |more: &[Arg]| {
            let mut all = args!["merge-tree", "--write-tree"].to_vec();
            all.extend(says.iter().chain(more).cloned());
            self.output(&all)
        };
        if !self.takes_no_base.load(Ordering::Relaxed) {
            let named = format!("--merge-base={base}");
            let out = merge(&args![not_a_rev(named), not_a_rev(ours), not_a_rev(theirs)])?;
            // How git says that it does not know an option: this one came with 2.40, and many a Mac has 2.39.
            if out.status.code() != Some(129) {
                return Ok(out);
            }
            self.takes_no_base.store(true, Ordering::Relaxed);
        }
        let (ours, theirs) = self.forked(base, ours, theirs)?;
        merge(&args![not_a_rev(ours), not_a_rev(theirs)])
    }

    /// The files of `ours` and `theirs` as commits that no ref keeps, which have the files of `base` in common.
    fn forked(&self, base: &str, ours: &str, theirs: &str) -> Result<(String, String)> {
        let commit = |of: &str, on: &[Arg]| self.probe(self.rev(&format!("{of}^{{tree}}"))?.into(), on);
        let base = commit(base, &[])?;
        let on = args!["-p", not_a_rev(&*base)];
        Ok((commit(ours, &on)?, commit(theirs, &on)?))
    }

    /// A commit of `tree` to ask git about, that no ref keeps. The same question again makes no new one, as its date is
    /// always 2100: git walks by date, and would read all of history before it came to an old one.
    pub(super) fn probe(&self, tree: Arg, on: &[Arg]) -> Result<String> {
        let (name, email) = identity();
        let mut all = args!["-c", not_a_rev(name), "-c", not_a_rev(email), "commit-tree", tree].to_vec();
        all.extend_from_slice(on);
        all.extend(args!["-m", "merge probe"]);
        let when = "@4102444800 +0000";
        self.exec(&all, &[("GIT_AUTHOR_DATE", when), ("GIT_COMMITTER_DATE", when)], None)
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn pick(
        &self,
        onto: &str,
        parent: &str,
        commit: &str,
    ) -> Result<std::result::Result<String, (String, Vec<String>)>> {
        let out = self
            .merge_from(parent, onto, commit, &args!["--name-only", "-z", "--no-messages"])
            .with_context(|| format!("replaying {commit} onto {onto} in memory"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut said = text.split('\0');
        let tree = said.next().unwrap_or_default().to_string();
        match out.status.code() {
            Some(0) => Ok(Ok(tree)),
            Some(1) if !tree.is_empty() => {
                let mut files: Vec<String> = said.take_while(|l| !l.is_empty()).map(str::to_string).collect();
                files.dedup();
                Ok(Err((tree, files)))
            }
            _ => {
                bail!(
                    "git merge-tree {commit} onto {onto} failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                )
            }
        }
    }

    pub(crate) fn reworded(&self, commit: &str, message: &str) -> Result<String> {
        let tree = self.tree_of(commit)?;
        let parent = self.rev_parse(&format!("{commit}^"))?;
        self.recommit_as(commit, &tree, &parent, Some(message))
    }

    pub(crate) fn recommit(&self, commit: &str, tree: &str, parent: &str) -> Result<String> {
        self.recommit_as(commit, tree, parent, None)
    }

    fn recommit_as(&self, commit: &str, tree: &str, parent: &str, message: Option<&str>) -> Result<String> {
        let meta = self.run(&args![
            "log",
            "-1",
            "--date=raw",
            "--format=%an%x00%ae%x00%ad%x00%cd",
            not_a_rev(commit)
        ])?;
        let mut f = meta.split('\0');
        let (name, email, authored, committed) =
            (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
        let message = match message {
            Some(m) => m.to_string(),
            None => crate::stack::carry::strip(&self.exec_raw(
                &args!["log", "-1", "--format=%B", not_a_rev(commit)],
                &[],
                None,
            )?),
        };
        let env = [
            ("GIT_AUTHOR_NAME", name),
            ("GIT_AUTHOR_EMAIL", email),
            ("GIT_AUTHOR_DATE", authored),
            ("GIT_COMMITTER_DATE", committed),
        ];
        self.exec(
            &args!["commit-tree", not_a_rev(tree), "-p", not_a_rev(parent), "-F", "-"],
            &env,
            Some(message.trim_end()),
        )
    }

    pub fn clash_text(&self, tree: &str, path: &str, context: usize) -> String {
        let text = self.run(&args!["show", not_a_rev(format!("{tree}:{path}")), "--"]).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let mut keep = vec![false; lines.len()];
        let mut open: Option<usize> = None;
        for (i, l) in lines.iter().enumerate() {
            if l.starts_with("<<<<<<<") {
                open = Some(i);
            } else if l.starts_with(">>>>>>>")
                && let Some(s) = open.take()
            {
                let end = (i + 1 + context).min(lines.len());
                keep[s.saturating_sub(context)..end].iter_mut().for_each(|k| *k = true);
            }
        }
        let mut out = Vec::new();
        let mut gap = false;
        for (i, l) in lines.iter().enumerate() {
            if keep[i] {
                if gap && !out.is_empty() {
                    out.push("…".to_string());
                }
                gap = false;
                out.push(format!("{:>5} {l}", i + 1));
            } else {
                gap = true;
            }
        }
        out.join("\n")
    }

    /// The branches that are checked out, and where. Not in a folder somebody deleted by hand.
    pub fn checkouts(&self) -> Result<std::collections::HashMap<String, PathBuf>> {
        let mut held = std::collections::HashMap::new();
        for (path, branch) in self.worktrees()?.into_iter().filter(|(path, _)| path.exists()) {
            // A rebase has HEAD off the branch it holds, and moves it when it is finished.
            let branch = branch.or_else(|| layout::rebased_in(&Git::open(&path).ok()?.git_dir));
            if let Some(branch) = branch {
                held.entry(branch).or_insert(path);
            }
        }
        Ok(held)
    }

    /// What was begun in this checkout and has to end before its branch moves.
    pub fn in_progress(&self) -> Result<Option<String>> {
        match self.unfinished() {
            Some(Unfinished::Rebase) => return Ok(Some("a rebase is in progress there".into())),
            Some(_) => return Ok(Some("a merge or cherry-pick is in progress there".into())),
            None => {}
        }
        if !self.names(&args!["ls-files", "--unmerged"])?.is_empty() {
            return Ok(Some("its index has a conflict nobody resolved".into()));
        }
        Ok(None)
    }

    pub fn cannot_follow(path: &Path, from: &str, to: &str) -> Result<Option<String>> {
        Ok(Git::stopped_by(path, from, to)?.map(|why| why.to_string()))
    }

    /// What keeps the checkout at `path` from going with its branch, `from` one commit `to` another.
    pub fn stopped_by(path: &Path, from: &str, to: &str) -> Result<Option<InTheWay>> {
        let at = Git::open(path)?;
        if let Some(why) = at.in_progress()? {
            return Ok(Some(InTheWay::Other(why)));
        }
        at.refresh_index();
        let out = at.output(&args!["read-tree", "-m", "-u", "-n", not_a_rev(from), not_a_rev(to)])?;
        if !out.status.success() {
            return Ok(Some(match in_its_way(&out.stderr) {
                InTheWay::Edits(named) => {
                    let (all, untracked) = (at.all_edited(named, from, to)?, at.in_the_way(from, &[to])?);
                    match all.iter().all(|f| untracked.contains(f)) {
                        true => InTheWay::Untracked(untracked),
                        false => InTheWay::Edits(all),
                    }
                }
                other => other,
            }));
        }
        let deleted = at.would_undelete(from, to)?;
        if !deleted.is_empty() {
            return Ok(Some(InTheWay::Deleted(deleted)));
        }
        let ignored = at.in_the_way(from, &[to])?;
        Ok((!ignored.is_empty()).then_some(InTheWay::Untracked(ignored)))
    }

    /// `named` and what else is edited of what the move changes: git stops at the first.
    fn all_edited(&self, mut named: Vec<String>, from: &str, to: &str) -> Result<Vec<String>> {
        let moving =
            self.names(&args!["diff", "--name-only", "--no-renames", not_a_rev(from), not_a_rev(to), "--"])?;
        let edited = self.status(&args!["--no-renames", "--untracked-files=all"])?;
        let work = self.work_here()?;
        let elsewhere = work.elsewhere();
        let is_edit = |p: &String| moving.contains(p) && !elsewhere.contains(&p.as_str());
        let more = edited.into_iter().map(|(_, path)| path).filter(is_edit);
        for path in more {
            if !named.contains(&path) {
                named.push(path);
            }
        }
        Ok(named)
    }

    fn would_undelete(&self, from: &str, to: &str) -> Result<Vec<String>> {
        let gone: Vec<String> = self
            .status(&args!["--no-renames", "--untracked-files=no"])?
            .into_iter()
            .filter(|(xy, _)| xy.contains('D'))
            .map(|(_, path)| path)
            .collect();
        if gone.is_empty() {
            return Ok(gone);
        }
        let moving =
            self.names(&args!["diff", "--name-only", "--no-renames", not_a_rev(from), not_a_rev(to), "--"])?;
        let moving: std::collections::HashSet<String> = moving.into_iter().collect();
        Ok(gone.into_iter().filter(|p| moving.contains(p)).collect())
    }

    pub fn in_the_way(&self, from: &str, tos: &[&str]) -> Result<Vec<String>> {
        let mut found = std::collections::BTreeSet::new();
        for to in tos {
            let added = self.names(&args![
                "diff",
                "--name-only",
                "--no-renames",
                "--diff-filter=A",
                not_a_rev(from),
                not_a_rev(*to),
                "--"
            ])?;
            found.extend(added.into_iter().filter(|p| self.root.join(p).symlink_metadata().is_ok()));
        }
        if found.is_empty() {
            return Ok(Vec::new());
        }
        let here: Vec<_> = found.iter().map(|p| literal(p)).collect();
        let tracked = self.names(&[&args!["ls-files", "--"], &here[..]].concat())?;
        let tracked: std::collections::HashSet<String> = tracked.into_iter().collect();
        Ok(found.into_iter().filter(|p| !tracked.contains(p)).collect())
    }

    /// The branches go, all of them or none, and then the checkouts that have them. Where one of those cannot
    /// follow after all, the rest do, and the record has the way back.
    pub fn move_branches(&self, moves: &[Move]) -> Result<()> {
        self.move_branches_and(moves, "")
    }

    /// The same, and in one go with it `also`, which is lines of `git update-ref --stdin`.
    pub(crate) fn move_branches_and(&self, moves: &[Move], also: &str) -> Result<()> {
        if moves.is_empty() && also.is_empty() {
            return Ok(());
        }
        let held = self.checkouts()?;
        let mut follow: Vec<(&Move, Git)> = Vec::new();
        for m in moves {
            if let Some(path) = held.get(&m.branch) {
                if let Some(why) = Git::stopped_by(path, &m.from, &m.to)? {
                    return Err(Held { branch: m.branch.clone(), path: path.clone(), why }.into());
                }
                let at = Git::open(path)?;
                at.refresh_index();
                follow.push((m, at));
            }
        }
        let files = follow.iter().map(|(m, at)| Files {
            root: at.root.clone(),
            from: m.from.clone(),
            to: m.to.clone(),
        });
        self.will_follow(&files.collect::<Vec<_>>())?;
        let script: String =
            moves.iter().map(|m| format!("update refs/heads/{} {} {}\n", m.branch, m.to, m.from)).collect();
        self.move_refs(&format!("{script}{also}"))?;
        let mut wrong = Vec::new();
        for (m, at) in &follow {
            let files = args!["read-tree", "-m", "-u", not_a_rev(&m.from), not_a_rev(&m.to)];
            if let Err(e) = at.run(&files) {
                wrong.push(format!(
                    "{} moved, and its files in {} did not: {e:#}",
                    m.branch,
                    at.root.display()
                ));
            }
        }
        ensure!(wrong.is_empty(), "{}", wrong.join("; "));
        self.all_followed();
        Ok(())
    }

    /// Each a line of `update-ref --stdin`. With no word that they end here git would make what had reached it
    /// of them when this was killed.
    fn move_refs(&self, script: &str) -> Result<()> {
        self.run_with_stdin(&args!["update-ref", "--stdin"], &format!("start\n{script}commit\n")).map(drop)
    }

    /// Whether git has taken the index from one tree to the other. It writes all of it in one go, so a path with
    /// neither's is what somebody staged over it, and says nothing.
    pub(super) fn index_went(&self, between: &Files) -> Result<bool> {
        let (from, to, _) = self.index_like(between)?;
        Ok(to > from)
    }

    /// Whether each path that goes from one to the other has something else staged.
    pub(super) fn is_staged_over(&self, between: &Files) -> Result<bool> {
        let (from, to, all) = self.index_like(between)?;
        Ok(all > 0 && from == 0 && to == 0)
    }

    /// How many paths the index has as the first has them, as the second has them, and how many differ between the two.
    fn index_like(&self, between: &Files) -> Result<(usize, usize, usize)> {
        let (from, to) = (not_a_rev(&between.from), not_a_rev(&between.to));
        let moving = self.names(&args!["diff", "--name-only", "--no-renames", from, to, "--"])?;
        let as_in = |tree: &str| -> Result<usize> {
            let differs = self.index_beside(tree)?;
            Ok(moving.iter().filter(|p| !differs.contains(*p)).count())
        };
        Ok((as_in(&between.from)?, as_in(&between.to)?, moving.len()))
    }

    fn index_beside(&self, tree: &str) -> Result<std::collections::HashSet<String>> {
        let of = not_a_rev(tree);
        let names = self.names(&args!["diff-index", "--cached", "--name-only", "--no-renames", of, "--"])?;
        Ok(names.into_iter().collect())
    }

    /// Makes the files whole again where git was cut off while it took them from one tree to the other: its
    /// index is written last, so that says which. What is neither's is a person's, and stays.
    pub(super) fn mend(&self, between: &Files) -> Result<()> {
        let (again, gone) = self.torn(between)?;
        for path in gone {
            let path = self.root.join(path);
            std::fs::remove_file(&path).with_context(|| format!("deleting {}", path.display()))?;
        }
        if !again.is_empty() {
            self.run_with_stdin(&args!["checkout-index", "-f", "-u", "-z", "--stdin"], &again)?;
        }
        Ok(())
    }

    pub(super) fn is_torn(&self, between: &Files) -> Result<bool> {
        let (again, gone) = self.torn(between)?;
        Ok(!again.is_empty() || !gone.is_empty())
    }

    /// The files the index has otherwise, each with a zero byte after it, and those it has not. What a person staged
    /// over it is whole.
    fn torn(&self, between: &Files) -> Result<(String, Vec<String>)> {
        let (here, there) = match self.index_went(between)? {
            true => (&between.to, &between.from),
            false => (&between.from, &between.to),
        };
        let listed = self.run(&args![
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--no-abbrev",
            not_a_rev(there),
            not_a_rev(here)
        ])?;
        let theirs = self.index_beside(here)?;
        let mut words = listed.split('\0');
        let (mut again, mut gone) = (String::new(), Vec::new());
        while let (Some(what), Some(path)) = (words.next(), words.next()) {
            let what: Vec<&str> = what.trim_start_matches(':').split(' ').collect();
            let [_, mode, was, is, _] = what[..] else { bail!("git diff-tree says {what:?}") };
            // Another repository in this one is not the index's to write.
            if mode == "160000" || theirs.contains(path) {
                continue;
            }
            let ours = |id: &str| id.bytes().any(|b| b != b'0');
            match self.file_is(path, if ours(was) { Some(there) } else { None }, ours(is).then_some(here))? {
                true if ours(is) => again.push_str(&format!("{path}\0")),
                true => gone.push(path.to_string()),
                false => {}
            }
        }
        Ok((again, gone))
    }

    /// Whether a file is another tree's, or as far as git had come with it: gone, or the first part of one.
    fn file_is(&self, path: &str, there: Option<&String>, here: Option<&String>) -> Result<bool> {
        let at = self.root.join(path);
        let Ok(meta) = at.symlink_metadata() else { return Ok(here.is_some()) };
        let now = match meta.is_symlink() {
            true => std::fs::read_link(&at)?.into_os_string().into_encoded_bytes(),
            false if meta.is_file() => std::fs::read(&at)?,
            false => return Ok(false),
        };
        let of = |tree: &String| -> Result<Vec<u8>> {
            let name = not_a_rev(format!("{tree}:{path}"));
            let out = match meta.is_symlink() {
                true => self.output(&args!["cat-file", "blob", name])?,
                false => self.output(&args!["cat-file", "--filters", name])?,
            };
            match out.status.success() {
                true => Ok(out.stdout),
                false => bail!("reading {path}: {}", String::from_utf8_lossy(&out.stderr).trim()),
            }
        };
        if let Some(tree) = here {
            let whole = of(tree)?;
            if whole == now {
                return Ok(false);
            }
            if whole.starts_with(&now) {
                return Ok(true);
            }
        }
        match there {
            Some(tree) => Ok(of(tree)?.starts_with(&now)),
            None => Ok(false),
        }
    }

    /// Why an index cannot go from one tree to another by itself.
    pub(super) fn cannot_stage(&self, from: &str, to: &str) -> Result<Option<String>> {
        let out = self.output(&args!["read-tree", "-m", "-i", "-n", not_a_rev(from), not_a_rev(to)])?;
        Ok(match out.status.success() {
            true => None,
            false => Some(in_its_way(&out.stderr).to_string()),
        })
    }
}

/// Why a checkout cannot go with its branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InTheWay {
    /// Work nobody committed is in these files, which the move changes.
    Edits(Vec<String>),
    /// These are deleted there and nobody committed that, and the move brings them back.
    Deleted(Vec<String>),
    /// These are in no commit there, ignored or not, and the move writes over them.
    Untracked(Vec<String>),
    /// Something was begun there, or git says something else.
    Other(String),
}

impl std::fmt::Display for InTheWay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let first = |files: &[String]| files.first().cloned().unwrap_or_default();
        let more = |files: &[String]| more_files(files.len().saturating_sub(1));
        match self {
            InTheWay::Edits(files) => {
                write!(f, "its uncommitted {}{} would have to change with it", first(files), more(files))
            }
            InTheWay::Deleted(files) => write!(
                f,
                "its uncommitted deletion of {}{} would have to change with it",
                first(files),
                more(files)
            ),
            InTheWay::Untracked(files) => f.write_str(&not_in_git(files, "")),
            InTheWay::Other(why) => f.write_str(why),
        }
    }
}

/// What git says stops it: a person's own work, by the file, or whatever else that is.
fn in_its_way(said: &[u8]) -> InTheWay {
    let said = String::from_utf8_lossy(said);
    let named = |l: &str| Some(l.strip_prefix("error: ")?.split('\'').nth(1)?.to_string());
    let files: Vec<String> = said
        .lines()
        .filter(|l| l.contains("not uptodate") || l.contains("overwritten"))
        .filter_map(named)
        .collect();
    match !files.is_empty() && !said.contains("fatal:") && !said.contains("unable to") {
        true => InTheWay::Edits(files),
        false => InTheWay::Other(format!("git would not move its files: {}", said.trim())),
    }
}

/// `at`: " in FOLDER", where that has to be said.
pub(crate) fn not_in_git(files: &[String], at: &str) -> String {
    use crate::text::{one_or, some};
    let (are, them) = (one_or(files.len(), "is", "are"), one_or(files.len(), "it", "them"));
    format!("{}{at} {are} not in git, and the move would write over {them}", some(files, 3))
}

/// A branch cannot move, as the checkout that has it cannot go along.
#[derive(Debug)]
pub(super) struct Held {
    branch: String,
    path: PathBuf,
    why: InTheWay,
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is checked out at {}, and {}", self.branch, self.path.display(), self.why)
    }
}

impl std::error::Error for Held {}

/// Why [`Git::advance`] left a branch where it is: nothing broke, and it is a person's to put right.
#[derive(Debug)]
pub struct NotUpdated {
    branch: String,
    why: Behind,
}

#[derive(Debug)]
enum Behind {
    /// It has commits that this one does not.
    Ahead(String),
    /// Its files, and the linked worktree they are in, where that is not the one this ran in.
    Held(InTheWay, Option<PathBuf>),
}

impl NotUpdated {
    pub(super) fn ahead(branch: &str, of: &str) -> Self {
        Self { branch: branch.into(), why: Behind::Ahead(of.into()) }
    }

    pub(super) fn held(git: &Git, by: Held) -> Self {
        let linked = Git::open(&by.path).is_ok_and(|at| at.git_dir != at.common_dir && at.root != git.root);
        Self { branch: by.branch, why: Behind::Held(by.why, linked.then_some(by.path)) }
    }

    /// `again`: what brings it up to date once that is put right.
    pub fn says(&self, again: &str) -> String {
        use crate::text::{one_or, some};
        let b = &self.branch;
        let there = |at: &Option<PathBuf>| {
            Some(format!(" in the worktree at {}", crate::config::home_short(at.as_ref()?)))
        };
        match &self.why {
            Behind::Ahead(of) => format!(
                "{b} was not updated: it has commits that are not on {of}. Push them or put them on another branch, \
                 then {again}"
            ),
            Behind::Held(InTheWay::Edits(files) | InTheWay::Deleted(files), at) => format!(
                "{b} was not updated: you have uncommitted changes in {}{}. Commit them or put them away, then {again}",
                some(files, 3),
                there(at).unwrap_or_default()
            ),
            Behind::Held(InTheWay::Untracked(files), at) => format!(
                "{b} was not updated: {}{} {} not in git, and {b} now brings its own. Move {} away, then {again}",
                some(files, 3),
                there(at).unwrap_or_else(|| " in your checkout".into()),
                one_or(files.len(), "is", "are"),
                one_or(files.len(), "it", "them")
            ),
            Behind::Held(InTheWay::Other(why), at) => {
                format!("{b} was not updated{}: {why}", there(at).unwrap_or_default())
            }
        }
    }
}

impl std::fmt::Display for NotUpdated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.says("try again"))
    }
}

impl std::error::Error for NotUpdated {}

fn more_files(n: usize) -> String {
    if n == 0 { String::new() } else { format!(" and {n} more file{}", crate::text::plural(n)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A git before 2.40 knows no `--merge-base`.
    #[test]
    fn commits_that_fork_merge_as_a_named_base_does() {
        let (dir, git) = super::super::tests::temp_repo();
        let add = |from: &str, branch: &str, files: &[(&str, &str)]| {
            let (name, email) = identity();
            git.run(&args!["checkout", "-q", "-B", not_a_rev(branch), not_a_rev(from)]).unwrap();
            for (file, text) in files {
                std::fs::write(dir.path().join(file), text).unwrap();
            }
            git.run(&args!["add", "-A"]).unwrap();
            let settings = args!["-c", not_a_rev(name), "-c", not_a_rev(email)];
            let commit = args!["commit", "-q", "-m", not_a_rev(branch)];
            git.run(&settings.into_iter().chain(commit).collect::<Vec<_>>()).unwrap();
        };
        let lines = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        add("main", "under", &[("a", lines), ("b", "b\n")]);
        add("under", "top", &[("a", &lines.replace('9', "nine"))]);
        add("under", "clean", &[("a", &lines.replace('1', "one"))]);
        add("under", "clash", &[("a", &lines.replace('9', "ten")), ("b", "c\n")]);
        let says = args!["--name-only", "-z", "--no-messages"];
        for (onto, code) in [("clean", 0), ("clash", 1), ("top", 0), ("main", 1)] {
            let named = git.merge_from("under", onto, "top", &says).unwrap();
            let (ours, theirs) = git.forked("under", onto, "top").unwrap();
            let all = args!["merge-tree", "--write-tree"].into_iter().chain(says.clone());
            let all = all.chain(args![not_a_rev(ours), not_a_rev(theirs)]);
            let forked = git.output(&all.collect::<Vec<_>>()).unwrap();
            assert_eq!((named.status.code(), forked.status.code()), (Some(code), Some(code)), "{onto}");
            // The files that clash. The tree then has the names of the commits in it.
            let files =
                |out: &Output| String::from_utf8_lossy(&out.stdout).split_once('\0').unwrap().1.to_string();
            assert_eq!(files(&named), files(&forked), "{onto}");
            assert!(code == 1 || named.stdout == forked.stdout, "{onto}");
        }
    }
}
