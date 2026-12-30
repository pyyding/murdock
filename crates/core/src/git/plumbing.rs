use anyhow::{Context, Result, bail};

use super::{Arg, Git, args, not_a_rev};

/// A path given back to git as that path alone, where it would else read a pattern in it.
pub(super) fn literal<'a>(path: &str) -> Arg<'a> {
    not_a_rev(format!(":(literal){path}"))
}

impl Git {
    /// The paths a git command lists, each as it is. Git says them between NULs, the one byte a path
    /// cannot hold: by the line it puts a name with a letter like `ü` in quotes and spells it in bytes.
    pub(super) fn names(&self, asked: &[Arg]) -> Result<Vec<String>> {
        let mut args = asked.to_vec();
        args.insert(1, "-z".into());
        Ok(self.run(&args)?.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
    }

    /// What `git status` says of each path: its two letters, and the path as it is now.
    pub(super) fn status(&self, how: &[Arg]) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        let mut said = self.names(&[&args!["status", "--porcelain=v1"], how].concat())?.into_iter();
        while let Some(line) = said.next() {
            let Some((xy, path)) = line.split_at_checked(3) else { continue };
            if xy.contains(['R', 'C']) {
                said.next(); // what it was called before
            }
            out.push((xy[..2].to_string(), path.to_string()));
        }
        Ok(out)
    }

    /// Every checkout of the repository, the main one first, and the branch each has out.
    pub(crate) fn worktrees(&self) -> Result<Vec<(std::path::PathBuf, Option<String>)>> {
        let out = self.run(&args!["worktree", "list", "--porcelain", "-z"])?;
        let one = |entry: &str| {
            let says = |what: &str| entry.split('\0').find_map(|l| l.strip_prefix(what));
            Some((says("worktree ")?.into(), says("branch refs/heads/").map(str::to_string)))
        };
        Ok(out.split("\0\0").filter_map(one).collect())
    }

    pub fn tracked_files(&self) -> Result<Vec<String>> {
        self.names(&args!["ls-files", "--cached", "--exclude-standard"])
    }

    pub fn staged_files(&self) -> Result<usize> {
        Ok(self.names(&args!["diff", "--staged", "--name-only"])?.len())
    }

    pub fn commit_tree(&self, tree: &str, parent: &str, message: &str) -> Result<String> {
        self.run(&args!["commit-tree", not_a_rev(tree), "-p", self.rev(parent)?, "-m", not_a_rev(message)])
    }

    pub fn update_branch(&self, branch: &str, new: &str, old: &str) -> Result<()> {
        self.run(&args![
            "update-ref",
            not_a_rev(format!("refs/heads/{branch}")),
            not_a_rev(new),
            not_a_rev(old)
        ])?;
        Ok(())
    }

    pub fn apply_index(&self, patch: &str) -> Result<()> {
        self.run_with_stdin(&args!["apply", "--index"], patch)?;
        Ok(())
    }

    pub fn apply_worktree(&self, patch: &str) -> Result<()> {
        self.run_with_stdin(&args!["apply"], patch)?;
        Ok(())
    }

    pub(crate) fn apply_and_amend(&self, patch: &str) -> Result<String> {
        if self.staged_files()? > 0 {
            bail!("something is staged already; commit or unstage it first");
        }
        self.apply_index(patch)?;
        if let Err(e) = self.run(&args!["commit", "--quiet", "--amend", "--no-edit"]) {
            self.run_with_stdin(&args!["apply", "--index", "-R", "--whitespace=nowarn"], patch)
                .with_context(|| format!("{e:#}; and the lines are still out of the files, and staged"))?;
            return Err(e);
        }
        self.rev_parse("HEAD")
    }

    pub fn checkout_new(&self, name: &str) -> Result<()> {
        self.run(&args!["checkout", "--quiet", "-b", not_a_rev(name)]).map(drop)
    }

    pub fn commit(&self, message: &str) -> Result<String> {
        self.run(&args!["commit", "--quiet", "-m", not_a_rev(message)])?;
        self.rev_parse("HEAD")
    }
}
