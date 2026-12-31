use std::borrow::Cow;

use anyhow::{Context, Result, bail};

use super::{Git, is_full_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rev(String);

impl std::fmt::Display for Rev {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Arg<'a> {
    Word(Cow<'a, str>),
    Rev(Rev),
}

impl Arg<'_> {
    pub(super) fn as_str(&self) -> &str {
        match self {
            Arg::Word(w) => w,
            Arg::Rev(r) => &r.0,
        }
    }
}

impl From<&'static str> for Arg<'_> {
    fn from(word: &'static str) -> Self {
        Arg::Word(Cow::Borrowed(word))
    }
}

impl From<Rev> for Arg<'_> {
    fn from(rev: Rev) -> Self {
        Arg::Rev(rev)
    }
}

impl From<&Rev> for Arg<'_> {
    fn from(rev: &Rev) -> Self {
        Arg::Rev(rev.clone())
    }
}

pub(crate) fn not_a_rev<'a>(word: impl Into<Cow<'a, str>>) -> Arg<'a> {
    Arg::Word(word.into())
}

macro_rules! args {
    ($($word:expr),* $(,)?) => { [$($crate::git::rev::Arg::from($word)),*] };
}
pub(crate) use args;

const GUESSES: [&str; 6] = ["log", "rev-list", "diff", "show", "reset", "checkout"];

pub(super) fn line<'a>(args: &'a [Arg]) -> Vec<&'a str> {
    let mut line: Vec<&str> = args.iter().map(Arg::as_str).collect();
    let guesses = line.iter().find(|w| !w.starts_with('-')).is_some_and(|c| GUESSES.contains(c));
    if guesses && args.iter().any(|a| matches!(a, Arg::Rev(_))) && !line.contains(&"--") {
        line.push("--");
    }
    line
}

pub fn on_origin(branch: &str) -> String {
    format!("refs/remotes/origin/{branch}")
}

impl Git {
    pub(crate) fn rev(&self, name: &str) -> Result<Rev> {
        if is_full_id(name) || name == "HEAD" {
            return Ok(Rev(name.to_string()));
        }
        if name.contains("..") {
            bail!("{name} is a range, not one revision");
        }
        let end = name.find(['~', '^', ':']).into_iter().chain(name.find("@{")).min().unwrap_or(name.len());
        let (base, asked) = name.split_at(end);
        if is_full_id(base) || base == "HEAD" {
            return Ok(Rev(name.to_string()));
        }
        if base == "@" {
            return Ok(Rev(format!("HEAD{asked}")));
        }
        let whole = base.starts_with("refs/").then(|| base.to_string());
        let full = whole
            .into_iter()
            .chain(["heads", "remotes", "tags"].map(|kind| format!("refs/{kind}/{base}")))
            .find(|r| self.ref_exists(r));
        if let Some(full) = full {
            return Ok(Rev(format!("{full}{asked}")));
        }
        let known = match base.starts_with('-') {
            true => None,
            false => self.run(&args!["rev-parse", "--verify", "-q", not_a_rev(name)]).ok(),
        };
        known.map(Rev).with_context(|| format!("{name} is no branch, tag or commit here"))
    }

    pub(super) fn rev_at(&self, name: &str, path: &str) -> Result<Rev> {
        let rev = if name.is_empty() { String::new() } else { self.rev(name)?.0 };
        Ok(Rev(format!("{rev}:{path}")))
    }

    pub(super) fn range(&self, base: &str, head: &str) -> Result<Rev> {
        Ok(Rev(format!("{}..{}", self.rev(base)?, self.rev(head)?)))
    }

    pub(super) fn either(&self, a: &str, b: &str) -> Result<Rev> {
        Ok(Rev(format!("{}...{}", self.rev(a)?, self.rev(b)?)))
    }

    /// Those of `ids`, all whole, that are commits here. One process, however many there are.
    pub(crate) fn commits_here(&self, ids: &[&str]) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let words = args!["cat-file", not_a_rev("--batch-check=%(objectname) %(objecttype)")];
        let said = self.run_with_stdin(&words, &ids.join("\n"))?;
        Ok(said.lines().filter_map(|l| l.strip_suffix(" commit")).map(str::to_string).collect())
    }

    /// The whole id of each of `ids` that is a commit here, whether it was given whole or cut short. One process.
    pub(crate) fn whole_ids(&self, ids: &[&str]) -> Result<Vec<Option<String>>> {
        let is_id = |id: &str| id.len() >= 7 && id.bytes().all(|b| b.is_ascii_hexdigit());
        let asked: Vec<&str> = ids.iter().copied().filter(|id| is_id(id)).collect();
        if asked.is_empty() {
            return Ok(vec![None; ids.len()]);
        }
        let words = args!["cat-file", not_a_rev("--batch-check=%(objectname) %(objecttype)")];
        let said = self.run_with_stdin(&words, &asked.join("\n"))?;
        let mut said = said.lines().map(|l| l.strip_suffix(" commit").map(str::to_string));
        Ok(ids.iter().map(|id| if is_id(id) { said.next().flatten() } else { None }).collect())
    }

    /// Those of `of`, whole ids of commits here, that none of `heads` has. One process.
    pub(crate) fn out_of(&self, of: &[&str], heads: &[String]) -> Result<Vec<String>> {
        if of.is_empty() {
            return Ok(Vec::new());
        }
        let mut asked: Vec<String> = of.iter().map(|id| id.to_string()).collect();
        for head in heads {
            asked.push(format!("^{}", self.rev_parse(head)?));
        }
        let lacks = self.run_with_stdin(&args!["rev-list", "--stdin"], &asked.join("\n"))?;
        let lacks: std::collections::HashSet<&str> = lacks.lines().collect();
        Ok(of.iter().filter(|id| lacks.contains(*id)).map(|id| id.to_string()).collect())
    }

    pub fn commit_id(&self, hash: &str) -> Result<String> {
        let commit = |id: &str| {
            let commit = not_a_rev(format!("{id}^{{commit}}"));
            let id = self.standing_text(&args!["rev-parse", "--verify", "-q", commit], "")?;
            anyhow::Ok(id.trim_end().to_string())
        };
        let missing = || format!("no commit {hash} here");
        if is_full_id(hash) {
            return commit(hash).with_context(missing);
        }
        if hash.len() < 7 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("{hash} is no commit's hash");
        }
        let found = self.run(&args!["rev-parse", not_a_rev(format!("--disambiguate={hash}"))])?;
        let mut commits = found.lines().filter_map(|id| commit(id).ok().filter(|c| c == id));
        match (commits.next(), commits.next()) {
            (Some(one), None) => Ok(one),
            (Some(_), Some(_)) => bail!("{hash} is the start of more than one commit's hash"),
            _ => bail!(missing()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// What makes git list paths.
    const LISTS: [&str; 9] = [
        "ls-files",
        "ls-tree",
        "--name-only",
        "--name-status",
        "--numstat",
        "--raw",
        "status",
        "grep",
        "list",
    ];

    /// The lines of `source` whose `args!` list paths and leave git to quote them: neither asked for
    /// between NULs, nor given straight to `Git::names`, which asks so.
    fn by_the_line(source: &str) -> Vec<usize> {
        let found = source.match_indices("args![").filter(|(at, _)| {
            let asked = &source[at + "args![".len()..];
            let mut open = 1;
            let end = asked.find(|c| {
                open += i32::from(c == '[') - i32::from(c == ']');
                open == 0
            });
            let words: Vec<&str> =
                asked[..end.unwrap_or(asked.len())].split('"').skip(1).step_by(2).collect();
            let before = source[..*at].trim_end_matches(['&', '[']);
            words.iter().any(|w| LISTS.contains(w))
                && !words.contains(&"-z")
                && !["names(", "status("].iter().any(|reader| before.ends_with(reader))
        });
        found.map(|(at, _)| source[..at].matches('\n').count() + 1).collect()
    }

    #[test]
    fn every_list_of_paths_is_read_between_nuls() {
        assert_eq!(by_the_line("\nself.run(&args![\"ls-files\", not_a_rev(x[0])])"), [2]);
        assert_eq!(by_the_line("let a = args![\"diff\", self.rev(r)?, \"--name-only\"];"), [1]);
        assert!(
            by_the_line("names(&[&args![\"ls-files\"], b]); run(&args![\"ls-tree\", \"-z\"])").is_empty()
        );

        let mut folders: Vec<PathBuf> = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut off = Vec::new();
        while let Some(folder) = folders.pop() {
            for at in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                if at.is_dir() {
                    folders.push(at);
                } else if at.extension().is_some_and(|e| e == "rs") && !at.ends_with("git/rev.rs") {
                    let source = std::fs::read_to_string(&at).unwrap();
                    off.extend(by_the_line(&source).iter().map(|line| format!("{}:{line}", at.display())));
                }
            }
        }
        assert!(off.is_empty(), "read these with `Git::names`: {off:#?}");
    }
}
