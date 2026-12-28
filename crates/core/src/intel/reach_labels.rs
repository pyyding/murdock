//! A repository's own answer key for Reach: commits with the front doors a reviewer should
//! (`real = true`) and should not (`real = false`) be shown, written by the people who know the
//! code, so a framework pack can be checked against them (`docs/code-intelligence.md` §12,
//! "Checking a repository's own doors").
//!
//! One file per commit, `<commit>.toml`. Written in this clone's own `.git/<ID>/reach/labels/`,
//! which git never sees; moved to the repository's `.<ID>/reach/labels/` and committed only when
//! the person shares them with their team. The clone keeps only its own verdicts, read over the
//! team's door by door.
//!
//! ```toml
//! commit = "9154ef4a…"
//! subject = "Fix the refund of a closed loan"
//!
//! [[door]]
//! label = "POST /v1/loans/{loanId}/transactions"
//! path = "…/LoanTransactionsApiResource.java"
//! real = true
//! why = "posting a refund runs the code the change edits"
//! ```
//!
//! A door is judged as a door — would a reviewer of this change want to open it — not by the
//! chain that found it. A real door the walk does not list is written down too, so it counts
//! against recall. Murdock's own `evals/reach/` is the same format over nine public repositories.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use super::deps::plain;
use super::entrypoints::Door;

/// One commit's verdicts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Labels {
    /// The full commit; its change is `<commit>^..<commit>`.
    pub commit: String,
    #[serde(default)]
    pub subject: String,
    /// Murdock's own eval names the corpus repository; a repository's own labels leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, rename = "door")]
    pub doors: Vec<Verdict>,
}

/// One door and whether a reviewer of the commit should be shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub label: String,
    pub path: String,
    pub real: bool,
    /// Real, and known not to be found: said in every check, and no failure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gap: bool,
    #[serde(default)]
    pub why: String,
}

impl Labels {
    pub fn verdict(&self, path: &str, label: &str) -> Option<&Verdict> {
        self.doors.iter().find(|v| v.path == path && v.label == label)
    }

    /// Set the verdict of a door, replacing any earlier one.
    pub fn set(&mut self, label: &str, path: &str, real: bool, why: &str) {
        match self.doors.iter_mut().find(|v| v.path == path && v.label == label) {
            Some(v) => {
                v.real = real;
                v.gap = false;
                v.why = why.to_string();
            }
            None => self.doors.push(Verdict {
                label: label.to_string(),
                path: path.to_string(),
                real,
                gap: false,
                why: why.to_string(),
            }),
        }
    }

    /// Say of a real door that it is known not to be found.
    pub fn set_gap(&mut self, label: &str, path: &str, why: &str) {
        self.set(label, path, true, why);
        if let Some(v) = self.doors.iter_mut().find(|v| v.path == path && v.label == label) {
            v.gap = true;
        }
    }

    pub fn gap(&self, label: &str, path: &str) -> Option<&Verdict> {
        self.verdict(path, label).filter(|v| v.gap)
    }
}

impl Labels {
    /// Give a door's verdict another label and path, as a pack now names the door; a verdict the
    /// new name already has stays, and the old one goes. False when the door has no verdict.
    pub fn rename(&mut self, label: &str, path: &str, new_label: &str, new_path: &str) -> bool {
        let Some(at) = self.doors.iter().position(|v| v.path == path && v.label == label) else {
            return false;
        };
        if self.verdict(new_path, new_label).is_some() {
            self.doors.remove(at);
        } else {
            self.doors[at].label = new_label.to_string();
            self.doors[at].path = new_path.to_string();
        }
        true
    }

    /// Take a door's verdict away. False when it had none.
    pub fn drop(&mut self, label: &str, path: &str) -> bool {
        let before = self.doors.len();
        self.doors.retain(|v| !(v.path == path && v.label == label));
        self.doors.len() < before
    }
}

/// Whether the team's committed labels hold a verdict on this door: this clone's file cannot take
/// it away, as `load` reads the team's under it.
pub fn is_teams(root: &Path, commit: &str, label: &str, path: &str) -> Result<bool> {
    Ok(read(&team(root).join("labels").join(name_of(commit)))?
        .is_some_and(|t| t.verdict(path, label).is_some()))
}

/// This clone's own `.git/<ID>/reach/`, where labels and the baseline are written.
fn own(root: &Path) -> PathBuf {
    crate::brand::clone_own(root, "reach").unwrap_or_else(|| crate::brand::shared(root, "reach"))
}

/// The repository's committed `.<ID>/reach/`: read, never written here.
fn team(root: &Path) -> PathBuf {
    crate::brand::shared(root, "reach")
}

/// Where `label` writes: this clone's `.git/<ID>/reach/labels/`.
pub fn dir(root: &Path) -> PathBuf {
    own(root).join("labels")
}

/// The baseline `check` compares with: this clone's, else the one the team committed.
pub fn baseline_path(root: &Path) -> PathBuf {
    let mine = baseline_to(root);
    let theirs = team(root).join("baseline.json");
    if !mine.is_file() && theirs.is_file() { theirs } else { mine }
}

/// Where `check --save` writes the baseline: this clone's.
pub fn baseline_to(root: &Path) -> PathBuf {
    own(root).join("baseline.json")
}

/// The commit of the labels that are of no commit: what the packs are known not to see at all.
pub const ALWAYS: &str = "";

fn name_of(commit: &str) -> String {
    if commit == ALWAYS {
        return "gaps.toml".into();
    }
    format!("{}.toml", crate::git::twelve(commit))
}

fn read(path: &Path) -> Result<Option<Labels>> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = plain::text(path).with_context(|| path.display().to_string())?;
    toml::from_str(&text).map(Some).with_context(|| path.display().to_string())
}

/// The labels for one commit: the team's, with this clone's verdicts over theirs door by door,
/// so what the team adds later still reads. An empty set for a commit neither labelled.
pub fn load(root: &Path, commit: &str) -> Result<Labels> {
    let name = name_of(commit);
    let theirs = read(&team(root).join("labels").join(&name))?;
    let mine = read(&dir(root).join(&name))?;
    let mut out =
        theirs.clone().unwrap_or_else(|| Labels { commit: commit.to_string(), ..Labels::default() });
    if let Some(mine) = mine {
        if !mine.subject.is_empty() {
            out.subject = mine.subject;
        }
        for v in mine.doors {
            match v.gap {
                true => out.set_gap(&v.label, &v.path, &v.why),
                false => out.set(&v.label, &v.path, v.real, &v.why),
            }
        }
    }
    Ok(out)
}

/// Every labelled commit but `ALWAYS`, this clone's and the team's, in file order, each as `load` reads it.
pub fn load_all(root: &Path) -> Result<Vec<Labels>> {
    let mut by_name: BTreeMap<std::ffi::OsString, PathBuf> = BTreeMap::new();
    for d in [team(root).join("labels"), dir(root)] {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for p in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "toml")) {
            if let Some(name) = p.file_name() {
                by_name.entry(name.to_os_string()).or_insert(p);
            }
        }
    }
    let mut out = Vec::new();
    for p in by_name.values() {
        let commit = read(p)?.map(|l| l.commit).unwrap_or_default();
        if commit != ALWAYS {
            out.push(load(root, &commit)?);
        }
    }
    Ok(out)
}

/// Write one commit's labels in this clone's folder, never into the repository: only the
/// verdicts that are not already the team's, so a verdict the team changes later still reads.
pub fn save(root: &Path, labels: &Labels) -> Result<PathBuf> {
    let name = name_of(&labels.commit);
    let theirs = read(&team(root).join("labels").join(&name))?.unwrap_or_default();
    let mine = Labels {
        doors: labels
            .doors
            .iter()
            .filter(|v| theirs.verdict(&v.path, &v.label) != Some(*v))
            .cloned()
            .collect(),
        ..labels.clone()
    };
    let path = dir(root).join(name);
    std::fs::create_dir_all(dir(root))?;
    std::fs::write(&path, toml::to_string_pretty(&mine)?)?;
    Ok(path)
}

/// The path and the label of each door that a walk listed. A label registered twice in a file is one.
pub type Listed = BTreeSet<(String, String)>;

pub fn listed(doors: &[Door]) -> Listed {
    doors.iter().map(|d| (d.path.clone(), d.label.clone())).collect()
}

/// How a walk did against the labels: totals over every commit scored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    /// Doors labelled real.
    pub real: usize,
    /// Of those, listed.
    pub real_listed: usize,
    /// Labelled doors the walk listed, and how many of them are real.
    pub listed: usize,
    pub listed_real: usize,
    /// Doors the walk listed that no label covers.
    pub unlabelled: usize,
}

impl Score {
    pub fn add(&mut self, labels: &Labels, found: &Listed) {
        for v in labels.doors.iter().filter(|v| v.real) {
            self.real += 1;
            self.real_listed += found.contains(&(v.path.clone(), v.label.clone())) as usize;
        }
        for (path, label) in found {
            match labels.verdict(path, label) {
                Some(v) => {
                    self.listed += 1;
                    self.listed_real += v.real as usize;
                }
                None => self.unlabelled += 1,
            }
        }
    }
}

/// What a walk changed against the baseline for one commit's labels: real doors it no longer
/// lists, and wrong doors it lists again. Empty is a pass.
/// A known gap is none, in the commit's own labels or in `always`.
pub fn regressions(labels: &Labels, always: &Labels, before: &Listed, now: &Listed) -> Vec<String> {
    let mut out = Vec::new();
    for v in labels.doors.iter().filter(|v| !v.gap && always.gap(&v.label, &v.path).is_none()) {
        let key = (v.path.clone(), v.label.clone());
        match (v.real, before.contains(&key), now.contains(&key)) {
            (true, true, false) => out.push(format!("lost the real door {}", v.label)),
            (false, false, true) => out.push(format!("lists the wrong door {} again", v.label)),
            _ => {}
        }
    }
    out
}

/// The real doors a walk does not list: those the labels ask for, and those known as a gap.
pub fn unlisted<'a>(
    labels: &'a Labels,
    always: &'a Labels,
    now: &Listed,
) -> (Vec<&'a Verdict>, Vec<&'a Verdict>) {
    let real = labels.doors.iter().filter(|v| v.real);
    real.filter(|v| !now.contains(&(v.path.clone(), v.label.clone())))
        .map(|v| always.gap(&v.label, &v.path).unwrap_or(v))
        .partition(|v| !v.gap)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Labels and the baseline are written in this clone's own folder, never into the
    /// repository's files; what the team committed is read under them.
    #[test]
    fn labels_are_written_in_the_clone_and_read_over_the_teams() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let shared = team(root).join("labels");
        std::fs::create_dir_all(&shared).unwrap();
        let write_team = |l: &Labels| {
            std::fs::write(shared.join(name_of(&l.commit)), toml::to_string(l).unwrap()).unwrap()
        };
        let mut theirs = Labels { commit: "bbbb".into(), subject: "s".into(), ..Labels::default() };
        theirs.set("GET /a", "a.ts", true, "team");
        write_team(&theirs);
        write_team(&Labels { commit: "aaaa".into(), subject: "s".into(), ..Labels::default() });
        // A verdict of mine on a commit the team labelled: written in the clone, alone.
        let mut mine = load(root, "bbbb").unwrap();
        mine.set("GET /b", "a.ts", false, "mine");
        let written = save(root, &mine).unwrap();
        assert!(written.starts_with(root.join(".git")), "{}", written.display());
        let kept: Labels = toml::from_str(&std::fs::read_to_string(&written).unwrap()).unwrap();
        assert_eq!(kept.doors.len(), 1, "only what is not the team's");
        // The team changes its verdict later: it still reads, under mine.
        theirs.set("GET /a", "a.ts", false, "team, later");
        write_team(&theirs);
        let read = load(root, "bbbb").unwrap();
        assert_eq!(read.verdict("a.ts", "GET /a").map(|v| v.real), Some(false));
        assert_eq!(read.verdict("a.ts", "GET /b").map(|v| v.why.as_str()), Some("mine"));
        let all: Vec<String> = load_all(root).unwrap().into_iter().map(|l| l.commit).collect();
        assert_eq!(all, vec!["aaaa".to_string(), "bbbb".to_string()]);
        assert!(baseline_to(root).starts_with(root.join(".git")));
        assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 2, "nothing written into the repository");
    }

    fn found(rows: &[&str]) -> Listed {
        rows.iter().map(|l| ("a.java".to_string(), l.to_string())).collect()
    }

    fn labels() -> Labels {
        let mut l = Labels { commit: "abc".into(), ..Labels::default() };
        l.set("GET /a", "a.java", true, "calls it");
        l.set("GET /b", "a.java", true, "missed");
        l.set("GET /c", "a.java", false, "a name match");
        l
    }

    #[test]
    fn a_walk_is_scored_door_by_door() {
        let mut s = Score::default();
        s.add(&labels(), &found(&["GET /a", "GET /c", "GET /d"]));
        assert_eq!((s.real, s.real_listed), (2, 1));
        assert_eq!((s.listed, s.listed_real), (2, 1));
        assert_eq!(s.unlabelled, 1);
    }

    #[test]
    fn a_regression_is_a_real_door_lost_or_a_wrong_one_back() {
        let l = labels();
        let before = found(&["GET /a", "GET /b"]);
        let now = found(&["GET /a", "GET /c"]);
        assert_eq!(
            regressions(&l, &Labels::default(), &before, &now),
            ["lost the real door GET /b", "lists the wrong door GET /c again"]
        );
        assert!(regressions(&l, &Labels::default(), &before, &before).is_empty());
        let mut always = Labels::default();
        always.set_gap("GET /a", "a.java", "known");
        let mut gap = l.clone();
        gap.set_gap("GET /b", "a.java", "known");
        assert_eq!(regressions(&gap, &always, &before, &now), ["lists the wrong door GET /c again"]);
    }

    #[test]
    fn a_real_door_not_listed_is_asked_for_unless_it_is_a_known_gap() {
        let mut l = labels();
        let now = found(&["GET /c"]);
        let said = |l: &Labels, always: &Labels| {
            let (unmet, gaps) = unlisted(l, always, &now);
            let of = |v: Vec<&Verdict>| v.into_iter().map(|v| v.label.clone()).collect::<Vec<_>>();
            (of(unmet), of(gaps))
        };
        let mut always = Labels::default();
        assert_eq!(said(&l, &always), (vec!["GET /a".into(), "GET /b".into()], vec![]));
        l.set_gap("GET /b", "a.java", "called by its name in a string");
        assert_eq!(said(&l, &always), (vec!["GET /a".into()], vec!["GET /b".into()]));
        always.set_gap("GET /a", "a.java", "the pack does not read it");
        assert_eq!(said(&l, &always).0, Vec::<String>::new());
        // A new verdict on it asks for the door again.
        l.set("GET /b", "a.java", true, "");
        assert_eq!(said(&l, &always).0, ["GET /b"]);
    }

    #[test]
    fn gaps_of_no_commit_keep_a_file_of_their_own_and_are_walked_by_nobody() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".git")).unwrap();
        std::fs::write(tmp.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let mut always = load(tmp.path(), ALWAYS).unwrap();
        always.set_gap("call route /a", "a.ts", "put together as it runs");
        assert!(save(tmp.path(), &always).unwrap().ends_with("labels/gaps.toml"));
        assert_eq!(load(tmp.path(), ALWAYS).unwrap(), always);
        assert_eq!(load_all(tmp.path()).unwrap(), Vec::new());
    }

    /// A verdict renamed is the same verdict under the new name, and one the new name already has
    /// wins; one dropped is gone. Neither touches another door.
    #[test]
    fn a_verdict_is_renamed_and_dropped() {
        let mut l = labels();
        let other = l.verdict("a.java", "GET /b").cloned();
        let was = l.verdict("a.java", "GET /a").cloned().unwrap();
        assert!(l.rename("GET /a", "a.java", "GET /a2", "b.java"));
        assert_eq!(l.verdict("a.java", "GET /a"), None);
        let now = l.verdict("b.java", "GET /a2").unwrap();
        assert_eq!((now.real, &now.why), (was.real, &was.why));
        assert!(l.rename("GET /a2", "b.java", "GET /b", "a.java"));
        assert_eq!(l.verdict("a.java", "GET /b").cloned(), other, "the verdict already there stays");
        assert_eq!(l.doors.len(), 2);
        assert!(!l.rename("GET /none", "a.java", "x", "y"));
        assert!(l.drop("GET /b", "a.java"));
        assert!(!l.drop("GET /b", "a.java"));
        assert_eq!(l.doors.iter().map(|v| v.label.as_str()).collect::<Vec<_>>(), ["GET /c"]);
    }

    #[test]
    fn labels_round_trip_through_their_file() {
        let root = std::env::temp_dir().join(crate::brand::temp_name("reach-labels"));
        let mut l = labels();
        l.commit = "0123456789abcdef".into();
        save(&root, &l).unwrap();
        assert_eq!(load(&root, "0123456789abcdef").unwrap(), l);
        assert_eq!(load_all(&root).unwrap(), vec![l]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
