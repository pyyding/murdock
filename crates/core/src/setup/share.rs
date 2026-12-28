use anyhow::Result;
use toml_edit::DocumentMut;

use super::edits::Edits;
use super::files;
use super::here::Here;
use super::mine::read;
use super::plan::{Planned, Refused, put, refuse, says};
use super::undo::{finish, take};
use super::{LOCAL_PRS, Layer, for_team, lines, team_file};
use crate::brand::{CLI, NAME};

const CODEX_PROJECT_DOC_MAX_BYTES: usize = 32 * 1024;

pub fn share(here: &Here) -> Result<Planned> {
    if let Some(why) = &here.broken {
        refuse!("{} does not parse ({why}): fix it first", here.team_name());
    }
    let mut team = here.team.clone();
    for (k, v) in &here.mine.layer().said {
        if for_team(k, v) {
            team.said.insert(k.clone(), v.clone());
        }
    }
    team.said.insert(LOCAL_PRS.into(), "on".into());
    let root = here.git.root();
    let mut edits = Edits::of(&here.mine);
    let team_files = files::of_team(here.git);
    let codex = files::personal("codex").and_then(|p| read(&p).ok().flatten()).map_or(0, |t| t.len());
    for file in &team_files {
        let text = edits.text(file)?.unwrap_or_default();
        let at = if text.len() + codex + 400 > CODEX_PROJECT_DOC_MAX_BYTES {
            lines::At::Top
        } else {
            lines::At::End
        };
        put(&mut edits, file, &text, CLI, at, Some(root))?;
    }
    let path = team_file(root);
    let before = edits.text(&path)?;
    edits.set(path, Some(team_toml(before.as_deref(), &team)?), says(&here.team, &team))?;

    let (writes, written) = edits.done(Some(root));
    let mut out = Planned { writes, ..Planned::default() };
    out.says.push(format!("Share your {NAME} setup with the team in {}.", here.repo.repo));
    if out.writes.is_empty() {
        out.says.push("This repository already has that setup.".into());
        return Ok(out);
    }
    out.says
        .push("Each person keeps their push and model settings. Your choices still take priority.".into());
    out.says.push(String::new());
    out.says.push("Files to change".into());
    out.says.extend(written);
    out.says.push(String::new());
    let commit: Vec<String> = out.writes.iter().map(|w| here.name_of(&files::real(&w.path))).collect();
    out.says.push(format!("Your team gets the setup once you commit and merge {}.", commit.join(", ")));
    if !root.join("CLAUDE.md").exists() {
        out.says.push("Claude Code reads AGENTS.md from version 2.1.277 on.".into());
    }
    if root.join("AGENTS.override.md").is_file() {
        out.says.push("Your Codex will not see AGENTS.md here: AGENTS.override.md stands in for it.".into());
    }
    out.says.push(format!("`{} setup unshare` removes the shared setup.", here.mine.cli));
    out.then.push(format!(
        "Commit these files, and nothing else, on a new branch from {}: {}.",
        here.trunk,
        commit.join(", ")
    ));
    Ok(out)
}

pub fn unshare(here: &Here) -> Result<Planned> {
    let root = here.git.root();
    let mut edits = Edits::of(&here.mine);
    let mut out = Planned::default();
    let path = team_file(root);
    if edits.text(&path)?.is_some() {
        edits.set(path, None, "the team's answers")?;
    }
    for file in files::of_team(here.git) {
        take(&mut edits, &mut out, &file, Some(root))?;
    }
    if !edits.any() {
        out.says.push(format!("{} has no shared setup on this branch.", here.repo.repo));
        return Ok(out);
    }
    let listed = here.git.tracked_paths()?;
    let committed: Vec<String> = edits
        .0
        .iter()
        .filter(|w| w.before != w.after)
        .map(|w| here.name_of(&files::real(&w.path)))
        .filter(|p| listed.contains(p))
        .collect();
    let mut out = finish(edits, out, Some(root), &format!("the shared setup in {}", here.repo.repo))?;
    if !committed.is_empty() {
        out.then
            .push(format!("Commit these files, and nothing else, on this branch: {}.", committed.join(", ")));
    }
    Ok(out)
}

fn team_toml(before: Option<&str>, team: &Layer) -> Result<String> {
    let head = format!(
        "# How coding agents work with {NAME} in this repository. `{CLI} rules` prints it as rules, and\n\
         # `{CLI} setup share` writes it again from the person's own setup.\n"
    );
    let mut doc: DocumentMut = before.unwrap_or(&head).parse()?;
    for (k, v) in &team.said {
        if doc.get(k).and_then(|i| i.as_str()) != Some(v) {
            doc[k] = toml_edit::value(v.as_str());
        }
    }
    // Comments alone are kept after the keys; the head belongs above them.
    let text = doc.to_string();
    Ok(match before {
        None if !text.starts_with('#') => format!("{head}{}", text.replace(&head, "")),
        _ => text,
    })
}
