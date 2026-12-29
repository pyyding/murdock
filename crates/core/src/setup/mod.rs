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

/// The answer to [`PUSH`] that is a yes to a draft of each finished change, with no question at the push.
pub const DRAFT: &str = "draft";

/// The key of an answer as it is typed, as the settings have it.
pub(crate) fn stored(key: &str) -> &str {
    if key == "descriptions.rules" { DESCRIPTION_RULES } else { key }
}

/// A path in the repository, which means the same on every computer.
fn inside(path: &str) -> bool {
    Path::new(path).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Whether an answer holds on the person's other computers too: those that name a folder here do not.
pub(crate) fn on_every_computer(key: &str, value: &str) -> bool {
    key != POINTER && (key != DESCRIPTION_RULES || inside(value) && !value.starts_with('~'))
}

fn for_team(key: &str, value: &str) -> bool {
    ![PUSH, POINTER].contains(&key) && (key != DESCRIPTION_RULES || inside(value))
}

/// The first is what holds where nothing was said.
pub const CHOICES: [(&str, &[&str]); 3] = [
    (LOCAL_PRS, &["on", "off"]),
    (DESCRIPTIONS, &["agent", "commits"]),
    (PUSH, &["ask", "branch", DRAFT, "open"]),
];

pub fn choices(key: &str) -> Option<&'static [&'static str]> {
    CHOICES.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn known(key: &str) -> bool {
    choices(key).is_some() || [DESCRIPTION_RULES, POINTER].contains(&key)
}

pub const WAYS: [(&str, &str); 3] = [
    ("Yolo", "set it up as shown"),
    ("Keep it local", "the same, but push nothing until I ask"),
    ("Make choices", "ask me one question at a time"),
];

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
            "What should I do when I finish a change?",
            &[
                ("push=draft", "push it as a draft pull request, without asking again"),
                ("push=ask", "keep it local until you ask"),
                ("push=open", "push it and open a pull request, after you see the plan"),
                ("push=branch", "push just the branch"),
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

    /// Whether this person's yes to their setup is one to a draft of each finished change: both answers are their own,
    /// in the words there are. What a default or a team fills in is no yes of theirs.
    pub fn drafts_unasked(&self) -> bool {
        let mine = |key: &str, value: &str| self.said.get(key) == Some(&(value.into(), From::Mine));
        mine(LOCAL_PRS, "on") && mine(PUSH, DRAFT)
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

    /// `setup apply` writes it at a first setup, as `oracle_cli_setup` has it.
    #[test]
    fn the_push_question_leads_with_what_a_first_setup_writes() {
        let all = questions();
        let push = all.iter().find(|q| q.answers.iter().any(|(a, _)| a.starts_with("push="))).unwrap();
        let (key, value) = push.answers[0].0.split_once('=').unwrap();
        assert_eq!((stored(key), value), (PUSH, DRAFT));
    }

    #[test]
    fn a_draft_goes_up_unasked_only_where_the_person_said_so_themselves() {
        let on = |push: &str| layer(&format!("local_prs = \"on\"\npush = \"{push}\""));
        let none = Layer::default();
        assert!(Answers::of(&none, &on(DRAFT)).drafts_unasked());
        for push in ["ask", "branch", "open", "Draft", "draft-unasked", "nightly"] {
            assert!(!Answers::of(&none, &on(push)).drafts_unasked(), "{push}");
        }
        assert!(!Answers::of(&none, &layer("local_prs = \"on\"")).drafts_unasked());
        assert!(!Answers::of(&on(DRAFT), &none).drafts_unasked(), "a team's file");
        for on_or_not in ["local_prs = \"off\"\n", "local_prs = \"disabled\"\n", "local_prs = \"On\"\n", ""] {
            let mine = layer(&format!("{on_or_not}push = \"draft\""));
            assert!(!Answers::of(&on(DRAFT), &mine).drafts_unasked(), "{on_or_not}, and on by the team");
        }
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
            let nothing = q.answers.iter().rposition(|(a, _)| a.is_empty());
            assert!(nothing.is_none_or(|at| at == 0), "{}: the default comes first", q.asks);
            for word in q.answers.iter().flat_map(|(a, _)| a.split_whitespace()) {
                let (key, value) = word.split_once('=').unwrap();
                let key = stored(key);
                let open = key == DESCRIPTION_RULES;
                assert!(open || choices(key).is_some_and(|c| c.contains(&value)), "{word}");
            }
        }
    }
}
