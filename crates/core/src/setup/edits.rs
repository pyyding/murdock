use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::files;
use super::mine::{Mine, name_of, read};
use crate::config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
    pub what: Vec<String>,
}

#[derive(Default)]
pub(super) struct Edits(pub Vec<Write>);

impl Edits {
    pub fn of(mine: &Mine) -> Edits {
        let before = Some(mine.text.clone()).filter(|t| !t.is_empty());
        Edits(vec![Write { path: mine.config.clone(), after: before.clone(), before, what: Vec::new() }])
    }

    pub fn any(&self) -> bool {
        self.0.iter().any(|w| w.before != w.after)
    }

    pub fn text(&self, path: &Path) -> Result<Option<String>> {
        match self.0.iter().find(|w| w.path == path) {
            Some(w) => Ok(w.after.clone()),
            None => read(path),
        }
    }

    pub fn set(&mut self, path: PathBuf, after: Option<String>, what: impl Into<String>) -> Result<()> {
        let what = what.into();
        if self.text(&path)? == after {
            return Ok(());
        }
        match self.0.iter_mut().find(|w| w.path == path) {
            Some(w) => {
                w.after = after;
                w.what.push(what);
            }
            None => {
                let before = read(&path)?;
                self.0.push(Write { path, before, after, what: vec![what] });
            }
        }
        Ok(())
    }

    pub fn done(self, root: Option<&Path>) -> (Vec<Write>, Vec<String>) {
        let writes: Vec<Write> = self.0.into_iter().filter(|w| w.before != w.after).collect();
        let says = writes
            .iter()
            .flat_map(|w| {
                let how = match (&w.before, &w.after) {
                    (None, _) => "new",
                    (_, None) => "deletes",
                    _ => "changes",
                };
                let head = format!("  {how:<8} {}", name_of(&files::real(&w.path), root));
                let mut lines = w.what.iter();
                let head = match lines.next() {
                    Some(first) => format!("{head}  {first}"),
                    None => head,
                };
                std::iter::once(head).chain(lines.map(|l| format!("           {l}")))
            })
            .collect();
        (writes, says)
    }
}

pub fn write(mine: &Mine, root: Option<&Path>, writes: &[Write]) -> Result<()> {
    let named = |p: &Path| name_of(&files::real(p), root);
    let shut: Vec<String> = writes.iter().filter(|w| !may_write(&w.path)).map(|w| named(&w.path)).collect();
    if !shut.is_empty() {
        bail!(
            "nothing was written: {} cannot be written from here. In a sandbox, ask to run this same command outside it",
            crate::text::and(&shut.iter().map(String::as_str).collect::<Vec<_>>())
        );
    }
    for w in writes {
        let (is, was) = (read(&w.path)?.unwrap_or_default(), w.before.clone().unwrap_or_default());
        if is != was {
            bail!("{} was changed in the meantime and nothing was written; run it again", named(&w.path));
        }
    }
    for w in writes {
        if w.path == mine.config {
            config::edit_config(&w.path, |doc| {
                let before = w.before.clone().unwrap_or_default();
                anyhow::ensure!(
                    doc.to_string() == before,
                    "the settings were changed in the meantime; run it again"
                );
                *doc = w.after.clone().unwrap_or_default().parse()?;
                Ok(())
            })?;
            continue;
        }
        let path = files::real(&w.path);
        match &w.after {
            Some(text) => replace(&path, text)?,
            None => std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?,
        }
    }
    Ok(())
}

fn may_write(path: &Path) -> bool {
    let path = files::real(path);
    if path.exists() && std::fs::File::options().append(true).open(&path).is_err() {
        return false;
    }
    let Some(dir) = path.ancestors().skip(1).find(|d| d.is_dir()) else { return false };
    let probe = dir.join(format!(".{}-{}", crate::brand::temp_name("setup"), std::process::id()));
    let made = std::fs::write(&probe, "").is_ok();
    let _ = std::fs::remove_file(&probe);
    made
}

fn replace(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("a file in a folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let made = dir.join(format!(".{}-{}", crate::brand::temp_name("setup"), std::process::id()));
    let put = || -> std::io::Result<()> {
        std::fs::write(&made, text)?;
        if let Ok(had) = path.metadata() {
            std::fs::set_permissions(&made, had.permissions())?;
        }
        std::fs::rename(&made, path)
    };
    put()
        .inspect_err(|_| drop(std::fs::remove_file(&made)))
        .with_context(|| format!("writing {}", path.display()))
}
