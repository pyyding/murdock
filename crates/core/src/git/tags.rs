//! The tags of a repository. Origin's are read into refs of our own (`brand::TAG_REFS`): nobody's `refs/tags` is
//! written, and one that was moved there is where it is now.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;

use super::{Git, args, not_a_rev};
use crate::brand::TAG_REFS;

const HERE: &str = "refs/tags/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    /// The commit it names, through every tag it is on.
    pub commit: String,
    /// When it was made, in Unix seconds: of one that is only a name, when its commit was.
    pub at: i64,
    /// Its commit's title.
    pub subject: String,
    /// The ref it was read from.
    pub from: String,
}

/// Who made a tag, which an old one may not say, when, and what they wrote. One that is only a name has none of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    pub by: Option<String>,
    pub at: i64,
    pub message: String,
}

const TAGS: &str = "--format=%(refname)%00%(objecttype)%00%(objectname)%00%(*objecttype)%00%(*objectname)%00%(creatordate:unix)%00%(subject)%00%(*subject)%00%(*committerdate:unix)";

impl Git {
    /// The tags, newest first. Origin's word goes before a tag of the same name here.
    pub fn tags(&self) -> Result<Vec<Tag>> {
        let out = self.run(&args!["for-each-ref", TAGS, HERE, TAG_REFS])?;
        let mut tags: BTreeMap<&str, Tag> = BTreeMap::new();
        let mut deeper = Vec::new();
        for line in out.lines() {
            let fields: Vec<&str> = line.split('\0').collect();
            let [from, kind, id, inner, inner_id, at, subject, inner_subject, inner_at] = fields[..] else {
                continue;
            };
            let Some(name) = from.strip_prefix(TAG_REFS).or_else(|| from.strip_prefix(HERE)) else {
                continue;
            };
            let (commit, subject) = match (kind, inner) {
                ("commit", _) => (id, subject),
                (_, "commit") => (inner_id, inner_subject),
                ("tag", "tag") => {
                    deeper.push(name);
                    ("", subject)
                }
                // A tag may name a file or a folder, which came in with nothing.
                _ => continue,
            };
            let tag = Tag {
                name: name.into(),
                commit: commit.into(),
                at: at.parse().or_else(|_| inner_at.parse()).unwrap_or_default(),
                subject: subject.into(),
                from: from.into(),
            };
            if from.starts_with(TAG_REFS) || !tags.contains_key(name) {
                tags.insert(name, tag);
            }
        }
        for name in deeper {
            let Some(tag) = tags.get_mut(name).filter(|tag| tag.commit.is_empty()) else { continue };
            match self.commit_id(&tag.from).and_then(|id| self.commit_of(&id)) {
                Ok(commit) => (tag.commit, tag.subject) = (commit.sha, commit.message.subject),
                Err(_) => drop(tags.remove(name)),
            }
        }
        let mut tags: Vec<Tag> = tags.into_values().collect();
        tags.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
        Ok(tags)
    }

    pub fn tagged(&self, tag: &Tag) -> Result<Option<Tagged>> {
        let format = "--format=%(objecttype)%00%(taggername)%00%(contents:subject)%00%(contents:body)%00";
        let out = self.exec_raw(&args!["for-each-ref", format, not_a_rev(tag.from.as_str())], &[], None)?;
        let fields: Vec<&str> = out.split('\0').collect();
        let ["tag", by, title, body, ..] = fields[..] else { return Ok(None) };
        let message = [title.trim(), body.trim()].join("\n\n").trim().to_string();
        let by = Some(by.to_string()).filter(|by| !by.is_empty());
        Ok(Some(Tagged { by, at: tag.at, message }))
    }

    /// Those of [`Git::tags`] that hold `commit`, by name.
    pub fn tags_holding(&self, commit: &str) -> Result<Vec<String>> {
        let commit = self.commit_id(commit)?;
        let held = ["for-each-ref", "--format=%(refname)", "--contains"].map(super::Arg::from);
        let mut asked = held.to_vec();
        asked.extend(args![self.rev(&commit)?, HERE, TAG_REFS]);
        let held = self.run(&asked)?;
        let held: std::collections::HashSet<&str> = held.lines().collect();
        if held.is_empty() {
            return Ok(Vec::new());
        }
        let here = |tag: &Tag| held.contains(tag.from.as_str());
        Ok(self.tags()?.into_iter().rev().filter(here).map(|tag| tag.name).collect())
    }

    /// The branches here and at origin, by name and each once, the one with the newest commit first.
    pub fn branches_by_date(&self) -> Result<Vec<String>> {
        let origin = "refs/remotes/origin/";
        let out = self.run(&args![
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)",
            "refs/heads/",
            origin
        ])?;
        let mut seen = std::collections::HashSet::new();
        let names = out.lines().filter_map(|r| r.strip_prefix("refs/heads/").or(r.strip_prefix(origin)));
        Ok(names.filter(|name| *name != "HEAD" && seen.insert(*name)).map(str::to_string).collect())
    }

    /// Reads origin's tags into refs of our own, with the commits they name.
    pub fn fetch_tags(&self) -> Result<()> {
        let quiet = ["--no-tags", "--prune", "--no-prune-tags", "--no-write-fetch-head", "--refmap="];
        self.fetch_with(&quiet, "origin", vec![format!("+{HERE}*:{TAG_REFS}*")])
    }

    /// It has only the newest part of its history, so what its tags name may be missing, and is a lot to fetch.
    pub fn is_shallow(&self) -> bool {
        self.common_dir.join("shallow").exists()
    }

    /// Each commit under `tips` and what it sits on, for `tags::Graph`.
    pub(crate) fn graph(&self, tips: &[&str]) -> Result<crate::tags::Graph> {
        if tips.is_empty() {
            return Ok(Default::default());
        }
        let words = args!["rev-list", "--topo-order", "--parents", "--stdin"];
        Ok(crate::tags::Graph::read(self.run_with_stdin(&words, &(tips.join("\n") + "\n"))?))
    }

    /// Of `ids`, which may be cut short, the commits that are here, in full.
    pub(crate) fn here_among(&self, ids: &[&str]) -> Result<HashMap<String, String>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let words = args!["cat-file", "--batch-check=%(objectname) %(objecttype)"];
        let out = self.output_of(&words, &(ids.join("\n") + "\n"))?;
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let full = said.lines().map(|line| line.strip_suffix(" commit"));
        Ok(ids.iter().zip(full).filter_map(|(id, full)| Some((id.to_string(), full?.to_string()))).collect())
    }

    /// The commits under `tips` that are not under `not`, by who wrote them, when and with what title.
    pub(crate) fn written(&self, tips: &[&str], not: &str) -> Result<HashMap<String, Written>> {
        let mut asked = tips.join("\n");
        asked.push_str(&format!("\n^{not}\n"));
        self.read_written(&args!["log", WRITTEN, "--stdin"], &asked)
    }

    pub(crate) fn written_each(&self, ids: &[&str]) -> Result<HashMap<String, Written>> {
        self.read_written(&args!["log", "--no-walk=unsorted", WRITTEN, "--stdin"], &(ids.join("\n") + "\n"))
    }

    fn read_written(&self, words: &[super::Arg], asked: &str) -> Result<HashMap<String, Written>> {
        let out = self.run_with_stdin(words, asked)?;
        let mut commits = HashMap::new();
        for line in out.lines() {
            let [id, on, who, title, at] = line.split('\0').collect::<Vec<_>>()[..] else { continue };
            let on = on.split(' ').next().filter(|on| !on.is_empty()).map(str::to_string);
            let written = Written { on, by: format!("{who}\0{title}"), at: at.parse().unwrap_or_default() };
            commits.insert(id.to_string(), written);
        }
        Ok(commits)
    }
}

const WRITTEN: &str = "--format=%H%x00%P%x00%an %at%x00%s%x00%ct";

/// A commit as a rebase leaves it: who wrote it, when and its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    /// The first it sits on.
    pub on: Option<String>,
    pub by: String,
    /// When it was put there, in Unix seconds.
    pub at: i64,
}
