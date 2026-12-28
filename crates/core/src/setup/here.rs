use std::path::{Path, PathBuf};

use anyhow::Result;

use super::files;
use super::mine::{Mine, name_of, read};
use super::{Answers, From, Layer, lines, parse_team, rules, team_file};
use crate::config::RepoRef;
use crate::git::Git;

pub struct Here<'a> {
    pub git: &'a Git,
    pub mine: Mine,
    pub repo: RepoRef,
    pub trunk: String,
    pub(super) team: Layer,
    pub(super) team_text: Option<String>,
    pub broken: Option<String>,
}

impl<'a> Here<'a> {
    pub fn read(git: &'a Git) -> Result<Here<'a>> {
        let team_text = read(&team_file(git.root()))?;
        let (team, broken) = team_text.as_deref().map(parse_team).unwrap_or_default();
        Ok(Here {
            mine: Mine::read()?,
            repo: git.repository()?,
            trunk: git.trunk()?,
            git,
            team,
            team_text,
            broken,
        })
    }

    pub fn listed(&self) -> bool {
        self.mine.cfg.picked(&self.repo).is_some_and(|p| !p.hidden)
    }

    pub fn answers(&self) -> Answers {
        let none = Layer::default();
        Answers::of(&self.team, if self.listed() { self.mine.layer() } else { &none })
    }

    pub fn title_rules(&self) -> Option<PathBuf> {
        let answers = self.answers();
        let file = self.git.root().join(answers.title_rules()?);
        let theirs = answers.from(super::DESCRIPTION_RULES) == Some(From::Team);
        (!theirs || files::real(&file).starts_with(files::real(self.git.root()))).then_some(file)
    }

    pub fn rules(&self) -> String {
        let stale = |p: &PathBuf| read(p).ok().flatten().is_some_and(|t| lines::has(&t) && lines::stale(&t));
        let place = rules::Place {
            cli: self.mine.cli.clone(),
            repo: self.repo.repo.clone(),
            trunk: self.trunk.clone(),
            team_file: self.team_name(),
            changed: self.team_text.is_some()
                && self.git.show_file(Some(&self.trunk), &self.team_name()).ok() != self.team_text,
            listed: self.listed(),
            stale: self
                .mine
                .personal()
                .into_iter()
                .filter(stale)
                .map(|p| (p, false))
                .chain(files::of_team(self.git).into_iter().filter(stale).map(|p| (p, true)))
                .collect(),
            broken: self.broken.clone(),
        };
        rules::text(&place, &self.answers())
    }

    pub fn has_team(&self) -> Option<String> {
        self.team_text.as_ref().map(|_| self.team_name())
    }

    pub(super) fn team_name(&self) -> String {
        self.name_of(&team_file(self.git.root()))
    }

    pub(super) fn name_of(&self, path: &Path) -> String {
        name_of(path, Some(self.git.root()))
    }
}
