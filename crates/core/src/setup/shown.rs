use std::path::Path;

use super::files;
use super::mine::Mine;
use super::{Answers, DESCRIPTIONS, DRAFT, LOCAL_PRS, Layer, PUSH};
use crate::artifact_files::{browser, goes};
use crate::brand::NAME;
use crate::config::home_short;
use crate::git::Git;

pub(super) fn explained(mine: &Mine, answers: &Answers) -> Vec<String> {
    let cli = &mine.cli;
    let mut out = vec![
        format!("{NAME} uses your choices across all connections, in repositories you pick now or later."),
        format!("Your agent runs `{cli} rules` before editing. Setup leaves your repositories untouched."),
        format!("Instructions found: {}", ways(mine).join(" · ")),
    ];
    out.extend(rows(mine, answers));
    if answers.drafts_unasked() {
        out.push(
            "A draft is seen by everyone who can read the repository. Nobody is asked to review it until it is \
             marked ready."
                .into(),
        );
    }
    if answers.set_up() == Some(true) {
        out.extend(pictures_that_stay(mine));
    }
    out.push(format!("To clear it, ask your agent (`{cli} setup clear`) or use Settings › Agents › Clear."));
    out.push(format!("To share it later, run `{cli} setup share` in a repository."));
    out
}

/// By what is kept here alone: no host is asked. One whose own upload is still tried is not said to take none.
fn pictures_that_stay(mine: &Mine) -> Vec<String> {
    let (cli, link) = (&mine.cli, browser::linked());
    let all = mine.cfg.configured();
    let used = all.iter().filter(|c| !goes::repositories(&mine.cfg, c).is_empty());
    used.filter(|c| !goes::of_connection(&mine.cfg, c, link.as_ref()).may_take())
        .map(|c| {
            let id = c.id();
            let named = crate::text::shell_arg(&id);
            format!(
                "Pictures your agent adds stay on this computer for {id}: `{cli} artifact storage status \
                 --connection {named}` says why."
            )
        })
        .collect()
}

pub(super) fn ways(mine: &Mine) -> Vec<String> {
    let mut out: Vec<String> = files::of_person().into_iter().map(|f| f.shown).collect();
    for p in mine.repos() {
        let Some(git) = p.path.as_deref().and_then(|d| Git::open(d).ok()) else { continue };
        let (found, more) = files::of_repository(&git);
        if found.is_empty() {
            continue;
        }
        let names: Vec<&str> = found.iter().map(|f| f.shown.as_str()).collect();
        out.push(format!("{}: {}", p.repo.repo, few(names, more)));
    }
    if out.is_empty() {
        out.push("none".into());
    }
    out
}

fn rows(mine: &Mine, answers: &Answers) -> Vec<String> {
    let was = Answers::of(&Layer::default(), mine.layer());
    let set_up = was.set_up().is_some();
    let mut out = Vec::new();
    let mut row = |name: &str, value: String, before: Option<String>| {
        let before =
            before.filter(|b| set_up && *b != value).map(|b| format!("   (was: {b})")).unwrap_or_default();
        out.push(format!("{name:<19} {value}{before}"));
    };
    fn plain(key: &str, value: &str) -> &'static str {
        match (key, value) {
            (LOCAL_PRS, "on") => "commit each finished change on its own branch without asking",
            (LOCAL_PRS, _) => "off: your agents get no rules from {NAME} and push nothing through it",
            (DESCRIPTIONS, "commits") => "from the commits",
            (PUSH, "branch") => "only the branch when done",
            (PUSH, DRAFT) => "a draft pull request for each finished change, without asking again",
            (PUSH, "open") => "open a pull request when done, after you see the plan",
            _ => "nothing: changes stay local until you ask",
        }
    }
    let said = |a: &Answers, key: &str| plain(key, a.get(key)).replace("{NAME}", NAME);
    let before = |key: &str| Some(said(&was, key));
    row("Local pull requests", said(answers, LOCAL_PRS), before(LOCAL_PRS));
    if answers.set_up() == Some(false) {
        return out;
    }
    let titles = |a: &Answers| {
        let by = match a.title_rules() {
            Some(f) => format!("by your rules in {}", home_short(Path::new(f))),
            None => format!("by {NAME}'s rules"),
        };
        match a.get(DESCRIPTIONS) {
            "agent" => by,
            _ => plain(DESCRIPTIONS, "commits").to_string(),
        }
    };
    row("Title & description", titles(answers), Some(titles(&was)));
    row("Push", said(answers, PUSH), before(PUSH));
    out
}

/// The first four, and how many there are beside them: the rest of `names` and `more`.
fn few(mut names: Vec<&str>, more: usize) -> String {
    let more = more + names.len().saturating_sub(4);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    names.truncate(4);
    format!("{}{more}", names.join(", "))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_file_that_is_not_named_is_counted() {
        for (listed, more, says) in
            [(4, 0, "x, x, x, x"), (5, 0, "x, x, x, x and 1 more"), (12, 3, "x, x, x, x and 11 more")]
        {
            assert_eq!(super::few(vec!["x"; listed], more), says);
        }
    }
}
