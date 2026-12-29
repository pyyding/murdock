use std::path::PathBuf;

use anyhow::{Context as _, Result};
use murdock_core::brand::NAME;
use murdock_core::config::home_short;
use murdock_core::git::Git;
use murdock_core::setup::files::{self, Found};
use murdock_core::setup::here::Here;
use murdock_core::setup::mine::Mine;
use murdock_core::setup::plan::{self, Ask, Planned, Refused};
use murdock_core::setup::{WAYS, edits, questions, share, undo};

use super::Args;
use super::safe::{self, Misuse, Plan};

fn checkout(dir: Option<&str>) -> Result<Git> {
    let at = match dir {
        Some(d) => PathBuf::from(d),
        None => std::env::current_dir()?,
    };
    Git::open(&at).context("run this inside a clone of the repository, or name its folder")
}

pub(super) fn rules_cmd(_: &Args) -> Result<()> {
    let Ok(git) = checkout(None) else {
        println!("No git repository here, so {NAME} has no rules for it. Work as you would without it.");
        return Ok(());
    };
    match Here::read(&git) {
        Ok(here) => print!("{}", here.rules()),
        Err(e) => {
            println!("{NAME} could not read its setup here: {e:#}. Work as you would without it, and say so.")
        }
    }
    Ok(())
}

pub(super) fn setup_cmd(args: &Args) -> Result<()> {
    let what = args.word(0).unwrap_or_default();
    let mine = Mine::read()?;
    if what.is_empty() {
        print!("{}", guide(&mine));
        return Ok(());
    }
    safe::a_code_with_yes(args)?;
    let refused = |e: anyhow::Error| match e.downcast::<Refused>() {
        Ok(r) => Misuse(format!("{r}\nnothing was changed")).into(),
        Err(e) => e,
    };
    match what {
        "apply" => {
            let planned = plan::apply(&mine, &asked(args)?).map_err(refused)?;
            carry_out(&mine, None, planned, args, What::Apply)
        }
        "clear" => {
            let mut planned = undo::clear(&mine)?;
            let mut shared: Vec<String> = mine
                .repos()
                .iter()
                .filter(|p| p.path.as_deref().is_some_and(|d| murdock_core::setup::team_file(d).is_file()))
                .map(|p| p.repo.repo.clone())
                .collect();
            let here_team = checkout(None).ok().and_then(|g| {
                let here = Here::read(&g).ok()?;
                here.has_team().map(|_| here.repo.repo.clone())
            });
            if let Some(name) = here_team
                && !shared.contains(&name)
            {
                shared.push(name);
            }
            if !shared.is_empty() {
                planned.says.push(format!(
                    "The shared setup in {} stays, and its rules hold there for you. `{} setup unshare` in a clone removes it.",
                    murdock_core::text::and(&shared.iter().map(String::as_str).collect::<Vec<_>>()),
                    mine.cli
                ));
            }
            carry_out(&mine, None, planned, args, What::Clear)
        }
        _ => {
            let git = checkout(args.word(1))?;
            let here = Here::read(&git)?;
            let planned = match what {
                "share" => share::share(&here),
                _ => share::unshare(&here),
            }
            .map_err(refused)?;
            carry_out(&here.mine, Some(git.root()), planned, args, What::Share)
        }
    }
}

#[derive(PartialEq)]
enum What {
    Apply,
    Clear,
    Share,
}

fn carry_out(
    mine: &Mine,
    root: Option<&std::path::Path>,
    planned: Planned,
    args: &Args,
    what: What,
) -> Result<()> {
    if planned.writes.is_empty() {
        planned.says.iter().for_each(|l| println!("{}", l.trim_end()));
        match what {
            What::Clear => println!("Nothing to clear: {NAME} is not set up for you."),
            What::Apply => println!("\nYour setup is up to date."),
            What::Share => {}
        }
    } else {
        let mut plan = Plan::new();
        planned.says.iter().for_each(|l| plan.say(l.trim_end()));
        let question = match what {
            What::Clear => "Clear your setup?",
            _ => "Write this?",
        };
        if !plan.ask(args, question)? {
            return Ok(());
        }
        edits::write(mine, root, &planned.writes)?;
        println!("\n{}", if what == What::Clear { "Cleared." } else { "Written." });
    }
    for line in &planned.then {
        println!("{line}");
    }
    if what == What::Apply {
        println!("Run `{} rules` in a repository to see what your agent will do.", mine.cli);
    }
    Ok(())
}

fn asked(args: &Args) -> Result<Ask> {
    let mut ask = Ask {
        agents: args.vals("--agent").map(String::from).collect(),
        pointer: args.val("--pointer").map(PathBuf::from),
        ..Ask::default()
    };
    for a in &args.words()[1..] {
        match a.split_once('=') {
            Some((k, v)) if !v.trim().is_empty() => ask.answers.push((k.to_string(), v.trim().to_string())),
            _ => return Err(Misuse(format!("`{a}` is no answer: KEY=VALUE\nnothing was changed")).into()),
        }
    }
    Ok(ask)
}

fn listed(found: &[Found], wide: usize) -> String {
    found.iter().map(|f| format!("     {:<wide$}  {}\n", f.shown, f.notes.join(" · "))).collect()
}

fn repositories(mine: &Mine) -> (String, Vec<Found>, usize) {
    let mut list = String::new();
    let mut found = Vec::new();
    let mut more = 0;
    for p in mine.repos() {
        let host = p.repo.provider.map(|k| k.label()).unwrap_or("its host");
        let git = p.path.as_deref().and_then(|d| Git::open(d).ok());
        let at = match (&git, &p.path) {
            (Some(g), _) => home_short(g.root()),
            (None, Some(d)) => format!("{}, which is not a clone now", home_short(d)),
            (None, None) => "no clone on this computer".into(),
        };
        list += &format!("     {:<20} {host} · {at}\n", p.repo.repo);
        let Some(git) = git else { continue };
        let (theirs, n) = files::of_repository(&git);
        more += n;
        found.extend(theirs.into_iter().map(|f| Found { shown: home_short(&f.path), ..f }));
    }
    (list, found, more)
}

fn guide(mine: &Mine) -> String {
    let cli = &mine.cli;
    let (repos, theirs, more) = repositories(mine);
    let repos = match repos.is_empty() {
        true => "     No repositories picked yet.\n".into(),
        false => repos,
    };
    let person = files::of_person();
    let wide = person.iter().chain(&theirs).map(|f| f.shown.chars().count()).max().unwrap_or(0).min(44);
    let mut found = listed(&person, wide) + &listed(&theirs, wide);
    if more > 0 {
        found += &format!(
            "     and {more} more deeper in their repositories: `git ls-files '*AGENTS.md' '*CLAUDE.md'`\n"
        );
    }
    if found.is_empty() {
        found = "     No instruction files found.\n".into();
    }
    let now = mine.now().map(|n| format!("Now: {n}\n")).unwrap_or_default();
    let mut asks = String::new();
    for (i, q) in questions().iter().enumerate() {
        asks += &format!("     {}. {}\n", i + 1, q.asks);
        for (give, means) in &q.answers {
            let give = if give.is_empty() { "(the default)" } else { give };
            asks += &format!("          {give:<36} {means}\n");
        }
    }
    let ways: String = WAYS.iter().map(|(name, means)| format!("       {name}: {means}\n")).collect();
    format!(
        "Set up {NAME} for the repositories this person picked across their connections, including any they add later.
{repos}{now}
1. Read these files to learn how they branch, commit, push and write pull requests.
   Look for pull request templates.
{found}
2. Preview the plan. Exit code 3 means nothing changed.
     {cli} setup apply --agent YOU
   Replace YOU with claude or codex. Repeat --agent for each one they use. For another agent,
   use --pointer FILE with the instructions it reads every session, outside all repositories.
   Add choices from step 4 only where their files or your memory differ from the defaults.
   If files disagree, take the safer choice. If one says to ask before a push, add push=ask.
   To switch it off or back on, add local_prs=off or local_prs=on.

3. Keep your first reply to one screen. Show the whole plan in a code block, without its --yes line.
   In one or two lines, link the files behind your choices. If a file says to ask before committing,
   point out that a yes allows commits on task branches. End with these choices:
{ways}
4. For Yolo or a yes, repeat the command with the --yes=CODE it printed.
   For Keep it local, run it again with push=ask added, show only the Push line of the new plan,
   and run that with its own --yes=CODE. They chose it: do not ask again.
   For Make choices, ask one question at a time. Give the options in plain words, suggested answer first.
   Use their instructions for that suggestion where you can. Preview their choices as in step 2.
   Show the new plan and wait for a yes before running it with its own --yes=CODE.
{asks}   If the plan changes, show it and ask again. Never edit setup files yourself.
   If the sandbox blocks a write, ask to run that same command outside it.

5. Run `{cli} rules` in one of their repositories. In three lines, explain what you will do from now on.
   Where drafts go up by themselves, add that `keep this one local` is enough for a single change.
   Offer to make a local pull request for their current branch or next change.
   If a preference came only from memory, offer to add it to their instructions. Get a separate yes first.

Later, if asked, use `{cli} setup clear` to clear their setup or `{cli} setup share` in a repository
to share it with that team. Show the plan and wait for a yes.
"
    )
}

#[cfg(test)]
mod tests {
    use super::super::spec;
    use murdock_core::brand::CLI;
    use murdock_core::setup::rules::{self, Place};
    use murdock_core::setup::{Answers, CHOICES, DESCRIPTION_RULES, Layer, PUSH, prompt, questions};

    fn commands(text: &str) -> Vec<Vec<String>> {
        let cli = format!("{CLI} ");
        let quoted = text.split('`').skip(1).step_by(2).filter(|c| c.starts_with(&cli));
        let alone = text.lines().map(str::trim).filter(|l| l.starts_with(&cli) && !l.contains('`'));
        let words = |c: &str| {
            let plain = c.replace(" -m \"", "\" -m \"");
            plain.split('"').next().unwrap_or_default().split_whitespace().skip(1).map(String::from).collect()
        };
        quoted.chain(alone).map(words).collect()
    }

    fn all_run(text: &str) -> usize {
        let found = commands(text);
        for words in &found {
            let first = spec::find(&words[0]).unwrap_or_else(|| panic!("no command: {words:?}"));
            let path = first.path(&words[1..]);
            let known = |flag: &str| path.iter().any(|s| s.flag(flag).is_some());
            for flag in words.iter().filter(|w| w.starts_with("--")) {
                let flag = flag.split('=').next().unwrap();
                assert!(known(flag), "{words:?} has no {flag}");
            }
            if words[0] == "setup" && words.len() > 1 && !words[1].starts_with('-') {
                assert_eq!(path.len(), 2, "{words:?}");
            }
        }
        found.len()
    }

    fn every() -> Vec<Vec<(&'static str, &'static str)>> {
        CHOICES.iter().fold(vec![vec![]], |sets, (key, values)| {
            let with = |s: &Vec<(&'static str, &'static str)>| {
                let s = s.clone();
                values.iter().map(move |v| [s.clone(), vec![(*key, *v)]].concat()).collect::<Vec<_>>()
            };
            sets.iter().flat_map(with).collect()
        })
    }

    fn said(answers: &[(&str, &str)]) -> Answers {
        let said = answers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Answers::of(&Layer::default(), &Layer { said })
    }

    fn rules_of(answers: &[(&str, &str)]) -> String {
        let place = Place {
            cli: CLI.into(),
            repo: "widgets".into(),
            trunk: "main".into(),
            listed: true,
            ..Place::default()
        };
        rules::text(&place, &said(answers))
    }

    #[test]
    fn the_rules_name_only_commands_that_are_there() {
        for set in every() {
            let text = rules_of(&[&set[..], &[(DESCRIPTION_RULES, "titles.md")]].concat());
            let on = said(&set).set_up() == Some(true);
            assert_eq!(all_run(&text) > 0, on, "switched off, it tells nobody to run anything: {text}");
        }
    }

    #[test]
    fn an_agent_pushes_only_where_that_was_the_answer() {
        for set in every().into_iter().filter(|s| said(s).set_up() == Some(true)) {
            let text = rules_of(&set);
            let pushes = text.contains("git push") || text.contains(&format!("{CLI} push"));
            assert_eq!(pushes, !said(&set).is(PUSH, "ask"), "{text}");
        }
    }

    #[test]
    fn the_prompt_names_a_command_that_is_there() {
        assert_eq!(all_run(&prompt(CLI, true)), 1);
    }

    /// People answer people (2026-12-29): an agent is never led to a command that answers somebody.
    #[test]
    fn no_text_leads_an_agent_to_answer_a_person() {
        let page = include_str!("../../../../site/src/content/docs/agent-setup.md");
        let docs = include_str!("../../../../docs/agent-setup.md");
        let guide = include_str!("setup.rs").split("mod tests").next().unwrap().replace("{cli}", CLI);
        let questions: String =
            questions().iter().flat_map(|q| q.answers.iter().map(|(_, says)| format!("{says}\n"))).collect();
        let mut texts = vec![guide, page.into(), docs.into(), prompt(CLI, true), questions];
        texts.extend(every().iter().map(|set| rules_of(set)));
        for text in texts {
            assert!(!answers_people(&text), "{text}");
        }
        for writes in [
            "threads reply PR 7 TEXT",
            "threads resolve PR 7",
            "pr PR comment add TEXT",
            "pr 3 comment 7 edit TEXT",
        ] {
            assert!(answers_people(&format!("Run `{CLI} {writes}`.")), "{writes}");
        }
        assert!(!answers_people(&format!("Run `{CLI} comments PR`.")));
    }

    fn answers_people(text: &str) -> bool {
        commands(text).iter().any(|c| c[0] == "threads" || (c[0] == "pr" && c.iter().any(|w| w == "comment")))
    }

    /// Read before every change, so each word is paid for each time.
    #[test]
    fn the_rules_stay_short() {
        for set in every() {
            let words = rules_of(&set).split_whitespace().count();
            assert!(words <= 450, "{words} words: {set:?}");
        }
    }

    #[test]
    fn the_lines_name_commands_that_are_there() {
        assert_eq!(all_run(&murdock_core::setup::lines::block(CLI)), 2);
    }

    #[test]
    fn the_public_page_has_the_prompt_the_app_has() {
        let page = include_str!("../../../../site/src/content/docs/agent-setup.md");
        assert!(page.contains(&format!("\n{}\n```", prompt(CLI, true))), "{}", prompt(CLI, true));
    }
}
