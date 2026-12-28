use std::path::PathBuf;

use super::{Answers, DESCRIPTIONS, From, PUSH};
use crate::brand::NAME;
use crate::config::home_short;

#[derive(Debug, Clone, Default)]
pub struct Place {
    pub cli: String,
    pub repo: String,
    pub trunk: String,
    pub team_file: String,
    pub changed: bool,
    pub listed: bool,
    pub stale: Vec<(PathBuf, bool)>,
    pub broken: Option<String>,
}

pub fn text(place: &Place, answers: &Answers) -> String {
    let Place { cli, repo, trunk, .. } = place;
    match answers.set_up() {
        None if !place.listed => {
            return format!(
                "{repo} is not one of the repositories this person picked in {NAME}, so it has no rules here. Work \
                 as you would without it.\n"
            );
        }
        None => return format!("{NAME} is not set up for this person. Work as you would without it.\n"),
        Some(false) => {
            return format!("{NAME} is switched off for this person. Work as you would without it.\n");
        }
        Some(true) => {}
    }
    let whose = match answers.from(super::LOCAL_PRS) {
        Some(From::Team) => {
            let changed = if place.changed { ", changed on this branch" } else { "" };
            format!("the team's, from {}{changed}", place.team_file)
        }
        _ => "yours".to_string(),
    };
    let mut out = format!("{NAME} rules for {repo} ({whose})\n");
    let mut section = |title: &str, lines: &[String]| {
        out.push_str(&format!("\n{title}\n"));
        lines.iter().for_each(|l| out.push_str(&format!("- {l}\n")));
    };

    let written = match answers.is(DESCRIPTIONS, "commits") {
        false => format!(
            "read `{cli} pr conventions`, write the\n  title and description that way, then run \
             `{cli} track PARENT --title TEXT --description-file FILE`."
        ),
        true => format!("run `{cli} track PARENT`."),
    };
    section(
        "Local pull requests",
        &[
            format!(
                "Work on a task branch, never on {trunk}. On {trunk}, run `{cli} create NAME` before you edit."
            ),
            format!(
                "When a change is finished, commit it without asking, then {written}\n  PARENT is {trunk}, or the branch \
                 this one sits on. Do it for one commit too. It sends nothing anywhere.\n  Later commits \
                 on the branch need nothing more."
            ),
        ],
    );

    let show = "Show the person the plan it prints.";
    section(
        "Pushing",
        &[match answers.get(PUSH) {
            "branch" => {
                "When the change is done, push its branch: `git push -u origin BRANCH`. Open no pull request."
                    .into()
            }
            "draft" => format!("When the change is done: `{cli} push --draft`. {show}"),
            "open" => format!("When the change is done: `{cli} push`. {show}"),
            _ => "Push nothing and open no pull request unless the person asks in this conversation.".into(),
        }],
    );

    let mut always = vec![
        "This repository's own instruction files hold where they say otherwise. Tell the person once which rule \
         gave way.\n  Not for pushing: where a file says to push and the rule above does not, ask the person.\n  Nor for \
         the commit on a task branch: whoever set this up agreed to that, also where a file says to ask first."
            .into(),
        "Exit code 3 means a plan was printed and nothing changed. Show it, get a yes, then run the command again \
         with\n  the --yes=CODE it printed."
            .into(),
        format!(
            "Ask the person before `--rewrite`, `--over` or `{cli} merge setup --on`."
        ),
        format!(
            "“Make this one pull request” is `{cli} fold`, on the branch on top: it goes into the one under it. \
             Make no new branch for it."
        ),
        format!(
            "Reach (`{cli} intel entrypoints`) can miss or invent doors. Teach it only when the person asks for that:\n  \
             run `{cli} reach teach [FOLDER]` and follow it. What you write stays in this clone unless they ask to share it."
        ),
        format!(
            "`{cli} link [PR|BRANCH …]` prints the link that opens a pull request in {NAME}, also a local one. Write it out in \
             full: many chats open only web links, and one behind a title is lost there."
        ),
        "If a command cannot write `.git` from your sandbox, ask to run that same command outside it.".into(),
        format!(
            "The person wants a rule here changed: `{cli} setup` lists the answers, and \
             `{cli} setup apply KEY=VALUE` shows the plan."
        ),
        format!("The person wants {NAME} out, or cleared: `{cli} setup clear` shows what it takes out."),
    ];
    for (file, team) in &place.stale {
        let fix = if *team { "setup share" } else { "setup apply" };
        always.push(format!(
            "Out of date: the {NAME} lines in {}. Tell the person: `{cli} {fix}` shows the fix.",
            home_short(file)
        ));
    }
    if let Some(why) = &place.broken {
        always.push(format!("{} does not parse ({why}) and is not read. Tell the person.", place.team_file));
    }
    if !answers.unknown.is_empty() {
        always.push(format!(
            "This setup has answers this version does not know ({}), and {NAME}'s defaults hold for them.\n  Tell \
             the person: `{cli} update`.",
            answers.unknown.join(", ")
        ));
    }
    section("Always", &always);
    out
}
