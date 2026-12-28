pub mod edits;
pub mod files;
pub mod here;
pub mod lines;
pub mod mine;
pub mod plan;
pub mod rules;
pub mod share;
mod shown;
pub mod undo;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::brand::{CLI, NAME};

pub const TABLE: &str = "workflow";

pub const LOCAL_PRS: &str = "local_prs";
pub const DESCRIPTIONS: &str = "descriptions";
pub const DESCRIPTION_RULES: &str = "description_rules";
pub const PUSH: &str = "push";
pub const POINTER: &str = "pointer";

fn for_team(key: &str, value: &str) -> bool {
    let inside = |p: &str| Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    ![PUSH, POINTER].contains(&key) && (key != DESCRIPTION_RULES || inside(value))
}

pub const CHOICES: [(&str, &[&str]); 3] = [
    (LOCAL_PRS, &["on", "off"]),
    (DESCRIPTIONS, &["agent", "commits"]),
    (PUSH, &["ask", "branch", "draft", "open"]),
];

pub fn choices(key: &str) -> Option<&'static [&'static str]> {
    CHOICES.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn known(key: &str) -> bool {
    choices(key).is_some() || [DESCRIPTION_RULES, POINTER].contains(&key)
}

pub const WAYS: [(&str, &str); 2] =
    [("Yolo", "set it up as shown"), ("Make choices", "ask me one question at a time")];

pub struct Question {
    pub asks: &'static str,
    pub answers: Vec<(&'static str, String)>,
}

pub fn questions() -> Vec<Question> {
    let q = |asks, answers: &[(&'static str, &str)]| Question {
        asks,
        answers: answers.iter().map(|(a, m)| (*a, m.replace("{NAME}", NAME))).collect(),
    };
    vec![
        q(
            "How should I write the title and description?",
            &[
                ("", "follow {NAME}'s rules"),
                ("descriptions.rules=FILE", "use your rules or template"),
                ("descriptions=commits", "use the commit messages"),
            ],
        ),
        q(
            "What should I push when I finish?",
            &[
                ("", "nothing until you ask"),
                ("push=branch", "just the branch"),
                ("push=draft", "a draft pull request, after you see the plan"),
                ("push=open", "a pull request, after you see the plan"),
            ],
        ),
    ]
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Layer {
    #[serde(flatten)]
    pub said: BTreeMap<String, String>,
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        self.said.is_empty()
    }

    pub fn local_prs_on(&self) -> Option<bool> {
        self.said.get(LOCAL_PRS).map(|v| v == "on")
    }

    pub fn pointers(&self) -> Vec<PathBuf> {
        self.said.get(POINTER).into_iter().flat_map(|p| p.lines()).map(PathBuf::from).collect()
    }
}

impl<'de> Deserialize<'de> for Layer {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let toml::Value::Table(all) = toml::Value::deserialize(d)? else { return Ok(Layer::default()) };
        let word = |v: toml::Value| match v {
            toml::Value::String(s) => s,
            toml::Value::Boolean(on) => if on { "on" } else { "off" }.into(),
            other => other.to_string(),
        };
        Ok(Layer { said: all.into_iter().map(|(k, v)| (k, word(v))).collect() })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum From {
    Team,
    Mine,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    said: BTreeMap<String, (String, From)>,
    pub unknown: Vec<String>,
}

impl Answers {
    pub fn of(team: &Layer, mine: &Layer) -> Answers {
        let mut out = Answers::default();
        for (layer, from) in [(team, From::Team), (mine, From::Mine)] {
            for (key, value) in &layer.said {
                if from == From::Team && !for_team(key, value) {
                    continue;
                }
                out.said.insert(key.clone(), (value.clone(), from));
            }
        }
        out.unknown = out
            .said
            .iter()
            .filter(|(k, (v, _))| !known(k) || choices(k).is_some_and(|c| !c.contains(&v.as_str())))
            .map(|(k, (v, _))| format!("{k} = \"{v}\""))
            .collect();
        out
    }

    pub fn get(&self, key: &str) -> &str {
        let said = self.said.get(key).map(|(v, _)| v.as_str());
        match choices(key) {
            Some(all) => said.filter(|v| all.contains(v)).unwrap_or(all[0]),
            None => said.unwrap_or_default(),
        }
    }

    pub fn is(&self, key: &str, value: &str) -> bool {
        self.get(key) == value
    }

    pub fn from(&self, key: &str) -> Option<From> {
        self.said.get(key).map(|(_, f)| *f)
    }

    pub fn set_up(&self) -> Option<bool> {
        self.from(LOCAL_PRS).map(|_| self.is(LOCAL_PRS, "on"))
    }

    pub fn title_rules(&self) -> Option<&str> {
        Some(self.get(DESCRIPTION_RULES)).filter(|f| !f.is_empty())
    }
}

pub fn team_file(root: &Path) -> PathBuf {
    crate::brand::shared(root, &format!("{TABLE}.toml"))
}

pub fn parse_team(text: &str) -> (Layer, Option<String>) {
    match toml::from_str(text) {
        Ok(layer) => (layer, None),
        Err(e) => (Layer::default(), Some(e.message().to_string())),
    }
}

pub fn command() -> String {
    let named = std::env::split_paths(&crate::login_path::known()).any(|d| d.join(CLI).is_file());
    if named {
        return CLI.to_string();
    }
    // An AppImage runs from a folder that is gone when it ends.
    let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
    match image.or_else(crate::brand::program) {
        Some(path) => crate::text::shell_arg(&path.to_string_lossy()),
        None => CLI.to_string(),
    }
}

/// `picked` is whether the person has chosen any repository yet.
pub fn prompt(command: &str, picked: bool) -> String {
    let of = if picked { " for the repositories I picked" } else { "" };
    format!(
        "Set up {NAME}{of}. Run `{command} setup` and follow the steps. \
         Show me the plan and wait for my yes."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(text: &str) -> Layer {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn the_persons_answer_wins_key_by_key() {
        let team =
            layer("local_prs = \"on\"\ndescriptions = \"commits\"\ndescription_rules = \"docs/pr.md\"");
        let mine = layer("descriptions = \"agent\"");
        let a = Answers::of(&team, &mine);
        assert_eq!(
            (a.get(LOCAL_PRS), a.get(DESCRIPTIONS), a.title_rules()),
            ("on", "agent", Some("docs/pr.md"))
        );
        assert_eq!((a.from(DESCRIPTIONS), a.from(DESCRIPTION_RULES)), (Some(From::Mine), Some(From::Team)));
        let off = Answers::of(&team, &layer("local_prs = false"));
        assert_eq!(off.set_up(), Some(false), "one person can leave it");
        assert_eq!(Answers::default().set_up(), None);
    }

    #[test]
    fn a_team_never_says_whether_an_agent_pushes() {
        let team = layer("local_prs = \"on\"\npush = \"open\"");
        assert_eq!(Answers::of(&team, &Layer::default()).get(PUSH), "ask");
        assert_eq!(Answers::of(&Layer::default(), &team).get(PUSH), "open");
    }

    #[test]
    fn a_team_names_no_file_outside_its_repository() {
        for (file, holds) in
            [("docs/pr.md", true), ("/etc/hosts", false), ("../x.md", false), ("a/../../x", false)]
        {
            let team = layer(&format!("local_prs = \"on\"\ndescription_rules = \"{file}\""));
            let said = Answers::of(&team, &Layer::default());
            assert_eq!(said.title_rules().is_some(), holds, "{file}");
        }
    }

    #[test]
    fn what_a_newer_version_wrote_is_kept_and_said() {
        let text = "local_prs = \"on\"\ndescriptions = \"nightly\"\nrounds = 3\n";
        let a = Answers::of(&Layer::default(), &layer(text));
        assert_eq!(a.get(DESCRIPTIONS), "agent");
        assert_eq!(a.unknown, ["descriptions = \"nightly\"", "rounds = \"3\""]);
        let cfg = crate::config::Config::parse("workflow = 3\n[ui]\ntheme = \"paper\"").unwrap();
        assert!(cfg.workflow.is_empty() && cfg.ui.theme.is_some());
    }

    #[test]
    fn every_question_offers_answers_that_are_there() {
        for q in questions() {
            assert!(q.answers[0].0.is_empty(), "{}: the default is given as nothing", q.asks);
            for word in q.answers.iter().flat_map(|(a, _)| a.split_whitespace()) {
                let (key, value) = word.split_once('=').unwrap();
                let open = key == "descriptions.rules";
                assert!(open || choices(key).is_some_and(|c| c.contains(&value)), "{word}");
            }
        }
    }
}
