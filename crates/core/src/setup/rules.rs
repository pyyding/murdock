use std::path::PathBuf;

use super::{Answers, DESCRIPTIONS, DRAFT, From, PUSH};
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
            return format!(
                "{NAME} is switched off for this person: it gives no rules and pushes nothing. Work as you would \
                 without it.\n"
            );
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
    // As the push itself has it: where it would ask, no agent is told that it does not.
    let push = answers.get(PUSH);
    let pushing = match if push == DRAFT && !answers.drafts_unasked() { "ask" } else { push } {
        "branch" => {
            vec!["When the change is done, push its branch: `git push -u origin BRANCH`. Open no pull request."
                .into()]
        }
        DRAFT => vec![
            format!(
                "When the change is done, run `{cli} push --draft` without asking, and again after later commits."
            ),
            "Exit code 3 waits for a yes. On an error, say what went up and stop. Push no other way.".into(),
            "Asked to keep a change local: make its local pull request and stop there, until they ask for the push."
                .into(),
        ],
        "open" => vec![format!("When the change is done: `{cli} push`. {show}")],
        _ => {
            vec!["Push nothing and open no pull request unless the person asks in this conversation.".into()]
        }
    };
    section("Pushing", &pushing);
    section(
        "After a push",
        &[
            format!(
                "Comments: `{cli} comments PR`. Tell the person what is true in them and fix what they agree to.\n  \
                 The person answers people: write no reply."
            ),
            format!(
                "Why CI failed: `{cli} builds PR --log --tests`. Ask the person before `{cli} builds PR rerun NAME`."
            ),
            format!("A picture of the change: `{cli} asset add FILE --caption TEXT --describe`."),
        ],
    );

    let mut always = vec![
        "This repository's own instruction files hold where they say otherwise. Tell the person once which rule \
         gave way.\n  For pushing, whichever pushes less holds: where only a file says to push, ask the person.\n  Commit \
         on a task branch also where a file says to ask first: whoever set this up agreed to that."
            .into(),
        "Exit code 3 means a plan was printed and nothing changed. Show it, get a yes, then run the command again \
         with\n  the --yes=CODE it printed. Never a bare --yes."
            .into(),
        format!("Where a branch stands and what is next: `{cli} status`."),
        format!(
            "Ask the person before `--rewrite`, `--over` or `{cli} merge setup edit --on`."
        ),
        format!(
            "“Make this one pull request” is `{cli} fold` on the branch on top. Make no new branch."
        ),
        format!(
            "Reach (`{cli} intel entrypoints`) can miss or invent doors. Teach it only when the person asks for that:\n  \
             run `{cli} reach teach [FOLDER]` and follow it. What you write stays in this clone unless they ask to share it."
        ),
        format!(
            "`{cli} link [PR|BRANCH …]` prints the link that opens a pull request in {NAME}, also a local one. In a chat, \
             post the one `--web` gives."
        ),
        "If a command cannot write `.git` from your sandbox, ask to run that same command outside it.".into(),
        format!(
            "The person wants a rule changed, or {NAME} out: `{cli} setup` lists the answers; \
             `{cli} setup apply KEY=VALUE` and `{cli} setup clear` show their plan."
        ),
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
             the person: `{cli} setup` lists the answers there are, and `{cli} update` may know more.",
            answers.unknown.join(", ")
        ));
    }
    section("Always", &always);
    out
}
