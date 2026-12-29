use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, TableLike};

use super::edits::{Edits, Write};
use super::files::{self, absolute, found, in_repo};
use super::mine::Mine;
use super::shown::explained;
use super::{Answers, DESCRIPTION_RULES, DRAFT, LOCAL_PRS, Layer, POINTER, PUSH, TABLE, choices, lines};
use crate::brand::NAME;
use crate::config::{Config, home_short};
use crate::git::Git;

#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

macro_rules! refuse {
    ($($said:tt)*) => { return Err(Refused(format!($($said)*)).into()) };
}
pub(super) use refuse;

#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub answers: Vec<(String, String)>,
    pub agents: Vec<String>,
    pub pointer: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct Planned {
    pub says: Vec<String>,
    pub writes: Vec<Write>,
    pub then: Vec<String>,
}

pub fn apply(mine: &Mine, ask: &Ask) -> Result<Planned> {
    let mut doc: DocumentMut =
        mine.text.parse().with_context(|| format!("{} does not parse", home_short(&mine.config)))?;
    let before = mine.layer().clone();
    let mut layer = before.clone();
    let mut edits = Edits::of(mine);

    for (key, value) in &ask.answers {
        let stored = super::stored(key);
        if stored == DESCRIPTION_RULES {
            layer.said.insert(stored.into(), title_rules(value)?);
        } else if let Some(all) = choices(stored) {
            if !all.contains(&value.as_str()) {
                refuse!("{key} is one of {}, not `{value}`", all.join(", "));
            }
            layer.said.insert(stored.into(), value.clone());
        } else {
            refuse!("there is no answer called `{key}`; `{} setup` lists them", mine.cli);
        }
    }
    if !layer.said.contains_key(LOCAL_PRS) {
        layer.said.insert(LOCAL_PRS.into(), "on".into());
    }
    let on = layer.local_prs_on() == Some(true);
    if !on && let Some((key, value)) = ask.answers.iter().find(|(k, _)| k != LOCAL_PRS) {
        let given = ask.answers.iter().any(|(k, _)| k == LOCAL_PRS);
        let why = if given { "local_prs=off switches the setup off" } else { "the setup is switched off" };
        let way = if given { "leave one of them out" } else { "add local_prs=on" };
        refuse!("{why}, so {key}={value} would do nothing: {way}");
    }
    // Written down, so that what an absent answer means never changes for anybody.
    if on && before.local_prs_on().is_none() && !layer.said.contains_key(PUSH) {
        layer.said.insert(PUSH.into(), DRAFT.into());
    }

    let mut to: Vec<PathBuf> = mine.carrying(mine.personal());
    for agent in &ask.agents {
        match files::personal(agent) {
            Some(file) => to.push(file),
            None => refuse!(
                "--agent is claude or codex; for another agent, --pointer FILE is its own instruction file, outside \
                 every repository, that every session reads"
            ),
        }
    }
    if let Some(file) = &ask.pointer {
        let file = absolute(&file.to_string_lossy());
        if file.ancestors().skip(1).find(|d| d.is_dir()).is_some_and(|d| Git::open(d).is_ok()) {
            refuse!(
                "{} is in a repository: give your agent's own file, outside one. To give a repository's team the \
                 setup, `{} setup share` there does it.",
                home_short(&file),
                mine.cli
            );
        }
        let mut all = layer.pointers();
        if !all.contains(&file) {
            all.push(file.clone());
        }
        let all: Vec<String> = all.iter().map(|p| p.display().to_string()).collect();
        layer.said.insert(POINTER.into(), all.join("\n"));
        to.push(file);
    }
    if on && to.is_empty() {
        refuse!("say which agent this is for: --agent claude, --agent codex, or --pointer FILE for another");
    }
    if on {
        to.sort();
        to.dedup();
        for file in &to {
            let text = edits.text(file)?.unwrap_or_default();
            put(&mut edits, file, &text, &mine.cli, lines::At::End, None)?;
        }
    }

    if layer != before {
        set_layer(&mut doc, &layer)?;
    }
    let after = doc.to_string();
    Config::parse(&after).context("the settings would not parse")?;
    if !after.is_empty() {
        edits.set(mine.config.clone(), Some(after), says(&before, &layer))?;
    }
    edits.0.sort_by_key(|w| w.path == mine.config);

    let answers = Answers::of(&Layer::default(), &layer);
    let (writes, files) = edits.done(None);
    let mut out = Planned { writes, ..Planned::default() };
    out.says.extend(explained(mine, &answers));
    if out.writes.is_empty() {
        return Ok(out);
    }
    out.says.extend(files);
    if let Some(file) = &ask.pointer {
        out.says.push(format!(
            "Your agent has to read {} in every session. If it does not, name the file that it reads.",
            home_short(&absolute(&file.to_string_lossy()))
        ));
    }
    Ok(out)
}

pub(super) fn put(
    edits: &mut Edits,
    file: &Path,
    text: &str,
    cli: &str,
    at: lines::At,
    root: Option<&Path>,
) -> Result<()> {
    if lines::has(text) && !lines::stale(text) {
        return Ok(());
    }
    let after = match lines::put(text, cli, at) {
        Ok(after) => after,
        Err(e) => refuse!("{}: {e}; mend or delete them first", super::mine::name_of(file, root)),
    };
    let what = match (lines::has(text), text.is_empty()) {
        (true, _) => format!("update the {NAME} instructions"),
        (_, true) => format!("add {} about `{cli} rules`", lines::SAID),
        _ => format!("add {} about `{cli} rules` between markers", lines::SAID),
    };
    edits.set(file.to_path_buf(), Some(after), what)
}

fn title_rules(file: &str) -> Result<String> {
    let path = files::real(&found(file)?);
    if let Some(r) = in_repo(&path) {
        refuse!(
            "{} is a file of the repository {}, which a branch can change: give a copy of your own, outside it",
            r.inside,
            home_short(r.git.root())
        );
    }
    Ok(path.display().to_string())
}

pub(super) fn says(old: &Layer, new: &Layer) -> String {
    let changed = new
        .said
        .iter()
        .filter(|(k, v)| old.said.get(*k) != Some(v))
        .map(|(k, v)| format!("{k} = \"{}\"", v.replace('\n', ", ")));
    let gone = old.said.keys().filter(|k| !new.said.contains_key(*k)).map(|k| format!("{k} goes"));
    changed.chain(gone).collect::<Vec<_>>().join(", ")
}

pub(super) fn set_layer(doc: &mut DocumentMut, layer: &Layer) -> Result<()> {
    if layer.is_empty() {
        doc.remove(TABLE);
        return Ok(());
    }
    if !doc.get(TABLE).is_some_and(|t| t.is_table_like()) {
        doc.insert(TABLE, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    let table: &mut dyn TableLike =
        doc.get_mut(TABLE).and_then(|t| t.as_table_like_mut()).context("a table")?;
    let gone: Vec<String> =
        table.iter().map(|(k, _)| k.to_string()).filter(|k| !layer.said.contains_key(k)).collect();
    gone.iter().for_each(|k| drop(table.remove(k)));
    for (k, v) in &layer.said {
        if table.get(k).and_then(|i| i.as_str()) != Some(v) {
            table.insert(k, toml_edit::value(v.as_str()));
        }
    }
    Ok(())
}
