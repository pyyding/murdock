use super::workspace::git;
use super::{Args, kept_files};
use crate::session::connect;
use anyhow::{Context as _, Result, bail};
use murdock_core::{
    brand::CLI,
    forge::{
        Forge, PullRequest,
        artifacts::{self, Artifact, Kind},
    },
    stack::pr_of,
};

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

pub(super) fn artifact_cmd(args: &Args) -> Result<()> {
    match args.word(0) {
        Some("storage") => return kept_files::storage_cmd(&args.rest()),
        Some("setup") => return setup(),
        Some("add" | "remove" | "send") => return kept_files::kept_cmd(args),
        Some("list") => return list(args.val("--branch"), args.word(1)),
        _ => {}
    }
    let (sub, name, given) = asked(&args.words())?;
    if sub == "list" {
        return list(args.val("--branch"), args.word(0));
    }
    // A number is one kept here: no host takes a name of digits alone.
    if let ("show", Some(n)) = (sub, name.and_then(|n| n.parse::<usize>().ok())) {
        let (_, git) = git()?;
        let branch = match (args.val("--branch"), given) {
            (Some(b), _) => b.to_string(),
            (None, Some(id)) => connect()?.forge.get_pr(id)?.branch_here()?.to_string(),
            (None, None) => git.current_branch()?,
        };
        return kept_files::show_kept(&git, &branch, n);
    }
    let s = connect()?;
    let forge = s.forge.as_ref();
    let pr = match given {
        Some(id) => forge.get_pr(id)?,
        None => {
            let (_, git) = git()?;
            let branch = git.current_branch()?;
            pr_of(&git, forge, &branch)?.with_context(|| {
                format!("{branch} has no pull request on the host yet (`{CLI} push` makes it)")
            })?
        }
    };
    match sub {
        "show" => {
            let name = name.context("a name is missing")?;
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
        "publish" => {
            let file = name.context("a name is missing")?;
            let path = std::path::Path::new(file);
            let name = args.val("--name").map_or_else(|| artifacts::name_of(path), String::from);
            let commit = match args.val("--commit") {
                Some(c) => Some(s.git()?.rev_parse(c)?),
                None => pr.source_commit.clone(),
            };
            let text =
                std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let (kind, dir) = (artifacts::Kind::of(path), path.parent().unwrap_or(path));
            let with = || {
                let hash = &murdock_core::remote::hash(&text)[..12];
                let mut with = format!("  with {}: {} lines, {hash}", path.display(), text.lines().count());
                for file in artifacts::goes_up_before(&text, kind, dir) {
                    with.push_str(&format!("\n  {file} goes up with it"));
                }
                with
            };
            artifacts::pictures_are_here(&text, kind, dir)?;
            let over = artifacts::replaced(forge, pr.id, &name)?;
            if over.is_none() && args.on("--dry-run") {
                artifacts::named_well(&name)?;
                let at =
                    commit.as_deref().map(|c| format!(" at {}", artifacts::short(c))).unwrap_or_default();
                println!("put on #{}: artifact `{name}`{at}\n{}", pr.id, with());
                println!("dry run: nothing was changed");
                return Ok(());
            }
            if let Some(was) = over {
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
                plan.say(with());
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
        "unpublish" => {
            let name = name.context("a name is missing")?;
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
        _ => bail!("nothing was run: `{CLI} artifact --help`"),
    }
    Ok(())
}

/// The one list: what is on the pull request, by name, then what is kept here, by number. `of` is a pull
/// request's number or a branch, the checked-out one where neither is given. Where the host does not answer,
/// what is kept here is printed still, and the command fails: it never says that there are none.
fn list(flag: Option<&str>, of: Option<&str>) -> Result<()> {
    let id = of.and_then(|o| o.strip_prefix('#').unwrap_or(o).parse::<u64>().ok());
    let (says, on_host, kept) = if let Some(id) = id.filter(|_| flag.is_none()) {
        let s = connect()?;
        let pr = s.forge.get_pr(id)?;
        let kept = match (s.git.as_ref(), pr.branch_here()) {
            (Some(git), Ok(branch)) => kept_files::kept_lines(git, branch)?,
            _ => Vec::new(),
        };
        (format!("#{id}"), published(s.forge.as_ref(), &pr), kept)
    } else {
        let (_, git) = git()?;
        let branch = match flag.or(of) {
            Some(b) => b.to_string(),
            None => git.current_branch()?,
        };
        let kept = kept_files::kept_lines(&git, &branch)?;
        let on_host = connect().and_then(|s| match pr_of(&git, s.forge.as_ref(), &branch)? {
            Some(pr) => published(s.forge.as_ref(), &pr),
            None if kept.is_empty() && !git.branch_exists(&branch) => {
                bail!("there is no branch {branch} here")
            }
            None => Ok(Vec::new()),
        });
        (branch, on_host, kept)
    };
    if let Ok([]) = on_host.as_deref()
        && kept.is_empty()
    {
        println!("{says}: no artifacts");
    }
    on_host.iter().flatten().chain(&kept).for_each(|l| println!("{l}"));
    on_host.map(drop).with_context(|| format!("{says}: only what is kept here could be listed"))
}

fn published(forge: &dyn Forge, pr: &PullRequest) -> Result<Vec<String>> {
    let all = artifacts::list(forge, pr.id, None)?;
    let head = pr.source_commit.as_deref();
    Ok(all.iter().map(|a| format!("    {}  on #{}", line(a, head), pr.id)).collect())
}

/// What to do, the name or file it is about, and the pull request where one is given.
fn asked<'a>(words: &[&'a str]) -> Result<(&'a str, Option<&'a str>, Option<u64>)> {
    let (sub, mut rest) = match words.split_first() {
        Some((&s, rest)) if matches!(s, "show" | "publish" | "unpublish") => (s, rest),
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
        bail!(super::safe::Misuse("the last word is a pull request's number\nnothing was run".into()));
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
            ("show Perf", ("show", Some("Perf"), None)),
            ("show Perf 7", ("show", Some("Perf"), Some(7))),
            ("show 2026", ("show", Some("2026"), None)),
            ("unpublish 2026", ("unpublish", Some("2026"), None)),
            ("unpublish 2026 7", ("unpublish", Some("2026"), Some(7))),
        ] {
            assert_eq!(says(words), Some(is), "{words}");
        }
        for wrong in ["removee Perf", "Perf", "removee Perf 7"] {
            assert_eq!(says(wrong), None, "{wrong}");
        }
    }
}
