//! Whether a commit is still there after a rebase, a pull or an amend made others of it: by the change it makes and by
//! its message, whole.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail};

use super::{Git, args};

struct Made {
    id: String,
    parents: Vec<String>,
    who_when: String,
    message: String,
    change: Vec<u8>,
}

impl Git {
    /// Those of `commits` that none of `among` stands for. One does with the same change and message. So does one
    /// with the same message by the same person at the same time in the same file, where what is around the change is
    /// another now, if the commit would change nothing on that one. Each stands for one. A merge needs none where it is
    /// as git makes it by itself, in what it has and in what it says.
    pub(crate) fn not_kept(&self, commits: &[String], among: &[String]) -> Result<Vec<String>> {
        if commits.is_empty() || among.is_empty() {
            return Ok(commits.to_vec());
        }
        let (mut all, mut among) = (self.made(commits)?, self.made(among)?);
        // There may be all of trunk among them, so only those are read whose words are looked for.
        let words: HashSet<&str> = all.iter().map(|c| c.message.as_str()).collect();
        among.retain(|m| m.parents.len() == 1 && words.contains(m.message.as_str()));
        self.read_changes(&mut all)?;
        self.read_changes(&mut among)?;
        let mut kept = HashSet::new();
        for c in all.iter().filter(|c| c.parents.len() == 2) {
            if c.message.starts_with("Merge ") && !c.message.contains('\n') && self.merges_alone(c)? {
                kept.insert(c.id.clone());
            }
        }
        for same_change in [true, false] {
            for c in all.iter().filter(|c| c.parents.len() == 1) {
                let like = |m: &Made| {
                    m.message == c.message
                        && match same_change {
                            true => m.change == c.change,
                            false => m.who_when == c.who_when && self.share_a_file(&m.id, &c.id),
                        }
                };
                if !kept.contains(&c.id)
                    && let Some(i) = among.iter().position(like)
                    && (same_change || self.adds_nothing(&c.id, &among[i].id)?)
                {
                    among.remove(i);
                    kept.insert(c.id.clone());
                }
            }
        }
        Ok(commits.iter().filter(|c| !kept.contains(*c)).cloned().collect())
    }

    /// Whether git would put the two together the same with nobody's help.
    fn merges_alone(&self, merge: &Made) -> Result<bool> {
        let alone = self.squash_tree(&merge.parents[0], &merge.parents[1])?;
        Ok(alone.is_some_and(|tree| self.tree_of(&merge.id).is_ok_and(|has| has == tree)))
    }

    /// Without the change each makes.
    fn made(&self, commits: &[String]) -> Result<Vec<Made>> {
        let asked = commits.iter().map(|c| format!("{c}\n")).collect::<String>();
        let format = "--format=%H%x00%P%x00%an <%ae> %at%x00%B%x00";
        let said = self.exec_raw(
            &args!["log", "--no-walk=unsorted", "--stdin", "--encoding=UTF-8", format],
            &[],
            Some(&asked),
        )?;
        let fields: Vec<&str> = said.split('\0').collect();
        let made = fields.as_chunks::<4>().0.iter().map(|[id, parents, who_when, message]| Made {
            id: id.trim_start().to_string(),
            parents: parents.split_whitespace().map(str::to_string).collect(),
            who_when: who_when.to_string(),
            message: crate::stack::carry::strip(message).trim().to_string(),
            change: Vec::new(),
        });
        Ok(made.collect())
    }

    fn read_changes(&self, of: &mut [Made]) -> Result<()> {
        if of.is_empty() {
            return Ok(());
        }
        let mut changes = self.changes(&of.iter().map(|m| format!("{}\n", m.id)).collect::<String>())?;
        for m in of {
            m.change = changes.remove(&m.id).with_context(|| format!("git told nothing of {}", m.id))?;
        }
        Ok(())
    }

    /// The patch of each to the byte, but for where in a file it is. `git log --cherry-pick` goes by one that has no
    /// spaces in it.
    fn changes(&self, asked: &str) -> Result<HashMap<String, Vec<u8>>> {
        let out = self.output_of(
            &args![
                "diff-tree",
                "--stdin",
                "--always",
                "--root",
                "-r",
                "-p",
                "-U3",
                "--binary",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color"
            ],
            asked,
        )?;
        if !out.status.success() {
            bail!("git diff-tree failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let ids: HashSet<&[u8]> = asked.lines().map(str::as_bytes).collect();
        let mut changes: HashMap<String, Vec<u8>> = HashMap::new();
        let mut of = String::new();
        for line in out.stdout.split_inclusive(|b| *b == b'\n') {
            let bare = line.strip_suffix(b"\n").unwrap_or(line);
            if ids.contains(bare) {
                of = String::from_utf8_lossy(bare).into_owned();
                changes.entry(of.clone()).or_default();
                continue;
            }
            let line: &[u8] = match line {
                l if l.starts_with(b"@@ ") => b"@@\n",
                l if l.starts_with(b"index ") => b"",
                l => l,
            };
            changes.entry(of.clone()).or_default().extend_from_slice(line);
        }
        Ok(changes)
    }
}
