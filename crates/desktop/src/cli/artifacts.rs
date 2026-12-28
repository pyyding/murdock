use super::packs::{flag, plain};
use super::workspace::git;
use crate::session::connect;
use anyhow::{Context as _, Result, bail};
use murdock_core::{
    brand::CLI,
    cli,
    forge::{
        Forge,
        artifacts::{self, Artifact, Kind},
    },
    stack::pr_of,
};

const USAGE: &str = concat!(
    "usage: ",
    cli!(),
    " artifact [list] [PR] | show NAME [PR] | add FILE [--name NAME] [--commit SHA] [PR] | remove NAME [PR] | setup | storage"
);

/// How HTML artifacts open here, as Settings › Artifacts says it.
fn setup() -> Result<()> {
    let found = crate::app::artifact_page::setup::look();
    println!("{}. {}", found.opens.says(), found.why);
    if let Some((gives, command)) = &found.add {
        println!("{gives}, run:\n  {command}");
    }
    for p in &found.packages {
        println!("\n{}\n  {}\n  {}", p.name, p.about(), p.home);
    }
    Ok(())
}

pub(super) fn artifact_cmd(args: &[String]) -> Result<()> {
    if args.first().is_some_and(|a| a == "storage") {
        return super::assets::storage_cmd(&args[1..]);
    }
    let flag = |name: &str| flag(args, name).map(str::to_string);
    let positional = plain(args, &["--name", "--commit"]);
    if positional == ["setup"] {
        return setup();
    }
    let (sub, name, given) = asked(&positional)?;
    let s = connect()?;
    let forge = s.forge.as_ref();
    let pr = match given {
        Some(id) => forge.get_pr(id)?,
        None => {
            let (_, git) = git()?;
            let branch = git.current_branch()?;
            pr_of(&git, forge, &branch)?.with_context(|| {
                format!("{branch} has no pull request on the host yet; artifacts live on one (`{CLI} push` makes it)")
            })?
        }
    };
    match sub {
        "list" => {
            let all = artifacts::list(forge, pr.id, None)?;
            if all.is_empty() {
                println!("#{}: no artifacts", pr.id);
            }
            for a in &all {
                println!("{}", line(a, pr.source_commit.as_deref()));
            }
        }
        "show" => {
            let name = name.with_context(|| USAGE.to_string())?;
            let a = find(forge, pr.id, name)?;
            println!("{}\n", line(&a, pr.source_commit.as_deref()));
            if let Some(page) = &a.page {
                println!("{}\n", page_says(forge, &a, page));
            }
            // Read, never run: a page is its text here (`artifacts::reading`).
            match a.page.is_some() && a.body.is_empty() {
                true => {
                    let conn = s.config.connection_of(&s.repo).ok();
                    println!("{}", artifacts::page_text(forge, conn.as_ref(), pr.id, &a)?);
                }
                false => println!("{}", a.reading()),
            }
        }
        "add" => {
            let file = name.with_context(|| USAGE.to_string())?;
            let path = std::path::Path::new(file);
            let name = flag("--name").unwrap_or_else(|| artifacts::name_of(path));
            let commit = match flag("--commit") {
                Some(c) => Some(s.git()?.rev_parse(&c)?),
                None => pr.source_commit.clone(),
            };
            if let Some(was) = artifacts::replaced(forge, pr.id, &name)? {
                let mut plan = super::safe::Plan::new();
                plan.say(format!("replace on #{}: {}", pr.id, line(&was, None)));
                plan.say(said_now(&was));
                match was.comment {
                    Some(id) => plan.say(format!(
                        "its comment {id} is edited on {}, which keeps no earlier version",
                        forge.kind().label()
                    )),
                    None => plan.say(format!(
                        "it is {}'s: {} keeps their version, but shows yours from now on",
                        was.author,
                        forge.kind().label()
                    )),
                }
                let its = artifacts::page_kept(forge, &was);
                if let Some(file) = &its {
                    plan.say(format!(
                        "its page is deleted from {file}, unless the new page is the same file"
                    ));
                }
                for file in artifacts::goes_with(forge, pr.id, &name, std::slice::from_ref(&was))? {
                    if its.as_ref() != Some(&file) {
                        plan.say(format!("a page an earlier version left is deleted from {file}"));
                    }
                }
                let text =
                    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
                plan.say(format!(
                    "  with {}: {} lines, {}",
                    path.display(),
                    text.lines().count(),
                    &murdock_core::remote::hash(&text)[..12]
                ));
                if !plan.ask(args, "Replace it?")? {
                    return Ok(());
                }
            }
            let done = artifacts::publish(forge, pr.id, path, &name, commit.as_deref())?;
            println!(
                "#{}: {} artifact `{}`{}",
                pr.id,
                if done.made { "made" } else { "replaced" },
                done.artifact.name,
                done.artifact
                    .commit
                    .as_deref()
                    .map(|c| format!(" at {}", artifacts::short(c)))
                    .unwrap_or_default()
            );
            if let Some(page) = &done.artifact.page {
                println!("{}", page_says(forge, &done.artifact, page));
            }
            for file in &done.took_off {
                println!("an earlier page is deleted from {file}");
            }
            if let Some(why) = done.page_refused {
                println!("the page itself did not go up ({why}); the comment holds its text");
            }
        }
        "remove" => {
            let name = name.with_context(|| USAGE.to_string())?;
            let held = artifacts::removed(forge, pr.id, name)?;
            let Some(a) = held.first() else { bail!("#{} has no artifact `{name}`", pr.id) };
            let mut plan = super::safe::Plan::new();
            plan.say(format!("remove from #{}: {}", pr.id, line(a, None)));
            plan.say(said_now(a));
            match a.comment {
                None => plan.say(format!("{} deletes it with every version of it", forge.kind().label())),
                Some(_) => {
                    for file in artifacts::goes_with(forge, pr.id, name, &held)? {
                        if !held.iter().any(|b| artifacts::page_kept(forge, b).as_ref() == Some(&file)) {
                            plan.say(format!("a page an earlier version left is deleted from {file}"));
                        }
                    }
                    for b in &held {
                        plan.say(format!(
                            "its comment {} is deleted on {}",
                            b.comment.unwrap_or_default(),
                            forge.kind().label()
                        ));
                        match (artifacts::page_kept(forge, b), &b.page) {
                            (Some(file), _) => plan.say(format!("its page is deleted from {file}")),
                            (None, Some(page)) => plan.say(format!("its page stays at {page}")),
                            (None, None) => {}
                        }
                    }
                }
            }
            if !plan.ask(args, "Remove it?")? {
                return Ok(());
            }
            artifacts::remove(forge, pr.id, name)?;
            println!("#{}: removed artifact `{name}`", pr.id);
        }
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

/// What to do, the name or file it is about, and the pull request where one is given.
fn asked<'a>(words: &[&'a str]) -> Result<(&'a str, Option<&'a str>, Option<u64>)> {
    let (sub, mut rest) = match words.split_first() {
        Some((&s, rest)) if matches!(s, "list" | "show" | "add" | "remove") => (s, rest),
        _ => ("list", words),
    };
    let named = usize::from(sub != "list");
    // A number after the name is the pull request; without one, the checked-out branch's.
    let given = rest.last().and_then(|a| a.strip_prefix('#').unwrap_or(a).parse::<u64>().ok());
    let given = given.filter(|_| rest.len() > named);
    if given.is_some() {
        rest = &rest[..rest.len() - 1];
    }
    if rest.len() > named {
        bail!("{USAGE}");
    }
    Ok((sub, rest.first().copied(), given))
}

fn page_says(forge: &dyn Forge, a: &Artifact, page: &str) -> String {
    match artifacts::page_kept(forge, a) {
        Some(kept @ artifacts::Kept::Attachment(_)) => format!("the page is in {kept}"),
        _ => format!("the page: {page}"),
    }
}

fn find(forge: &dyn Forge, pr: u64, name: &str) -> Result<Artifact> {
    let all = artifacts::list(forge, pr, None)?;
    let mut named = all.iter().filter(|a| a.name == name);
    let first = named.next().with_context(|| format!("#{pr} has no artifact `{name}`"))?;
    Ok(all.iter().find(|a| a.name == name && a.mine).unwrap_or(first).clone())
}

/// What the yes to a plan covers. A page that is not in its comment is told by its name, which holds a
/// hash of what it says.
fn said_now(a: &Artifact) -> String {
    if let Some(page) = a.page.as_deref().filter(|_| a.body.is_empty()) {
        let page = murdock_core::artifact_files::attached::named(page).unwrap_or(page);
        return format!("  as it is now: the page {page}");
    }
    format!(
        "  as it reads now: {} lines, {}",
        a.body.lines().count(),
        &murdock_core::remote::hash(&a.body)[..12]
    )
}

fn line(a: &Artifact, head: Option<&str>) -> String {
    let kind = match a.kind {
        Kind::Markdown => "markdown",
        Kind::Html => "html",
    };
    let at = match &a.commit {
        Some(c) if a.behind(head) => format!("  at {} (possibly out of date)", artifacts::short(c)),
        Some(c) => format!("  at {}", artifacts::short(c)),
        None => String::new(),
    };
    format!("{kind:<8}  {}  by {}{at}", a.name, a.author)
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn a_name_is_no_pull_request_and_a_mistyped_word_no_list() {
        fn says(words: &str) -> Option<(&str, Option<&str>, Option<u64>)> {
            asked(&words.split_whitespace().collect::<Vec<_>>()).ok()
        }
        for (words, is) in [
            ("", ("list", None, None)),
            ("7", ("list", None, Some(7))),
            ("list #7", ("list", None, Some(7))),
            ("show Perf", ("show", Some("Perf"), None)),
            ("show Perf 7", ("show", Some("Perf"), Some(7))),
            ("show 2026", ("show", Some("2026"), None)),
            ("remove 2026", ("remove", Some("2026"), None)),
            ("remove 2026 7", ("remove", Some("2026"), Some(7))),
        ] {
            assert_eq!(says(words), Some(is), "{words}");
        }
        for wrong in ["removee Perf", "Perf", "removee Perf 7", "list Perf"] {
            assert_eq!(says(wrong), None, "{wrong}");
        }
    }
}
