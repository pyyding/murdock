use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use murdock_core::brand::CLI;
use murdock_core::config::Config;
use murdock_core::forge::{PrState, PullRequest, filter::Filter};
use murdock_core::git::{
    Commit,
    tags::{Tag, Tagged},
};
use murdock_core::session::repositories::{Place, repositories};
use murdock_core::session::tags::{Brings, NAMED, Other, TagDetail};
use murdock_core::session::{Session, connect, open_listed};
use murdock_core::text::{plural, truncate};
use murdock_core::work::spawn_scoped;
use serde_json::{Value, json};

use super::safe::Misuse;
use super::stack::print_json;
use crate::when;

const USAGE: &str = "tags [TAG [--from TAG|BRANCH]] [--find TEXT] [--all] [--limit N] [--pr PR] [--json]";

#[derive(Default)]
struct Asked<'a> {
    tag: Option<&'a str>,
    from: Option<&'a str>,
    find: Option<&'a str>,
    pr: Option<&'a str>,
    limit: Option<&'a str>,
    all: bool,
    json: bool,
}

impl<'a> Asked<'a> {
    fn read(args: &'a [String]) -> Result<Self> {
        let mut asked = Self::default();
        let mut words = args.iter().map(String::as_str);
        while let Some(word) = words.next() {
            match word {
                "--json" => asked.json = true,
                "--all" => asked.all = true,
                "--from" => asked.from = words.next(),
                "--find" => asked.find = words.next(),
                "--limit" => asked.limit = words.next(),
                "--pr" => asked.pr = words.next(),
                tag if asked.tag.is_none() => asked.tag = Some(tag),
                _ => bail!(Misuse(format!("usage: {CLI} {USAGE}"))),
            }
        }
        let lists = asked.find.is_some() || asked.limit.is_some() || asked.all;
        let ways = [asked.tag.is_some(), asked.pr.is_some(), lists].into_iter().filter(|way| *way).count();
        if ways > 1 || (asked.from.is_some() && asked.tag.is_none()) {
            bail!(Misuse(format!("usage: {CLI} {USAGE}")));
        }
        Ok(asked)
    }
}

pub(super) fn tags_cmd(args: &[String]) -> Result<()> {
    let asked = Asked::read(args)?;
    match (asked.tag, asked.pr) {
        (Some(tag), _) => one(tag, asked.from, asked.json),
        (None, Some(pr)) => holding(pr, asked.json),
        (None, None) => list(&asked),
    }
}

/// Has origin and the host asked. Where one does not answer, what was known before is shown and stderr says so.
fn ask(s: &Session, back: bool) {
    let oldest = || s.tags().ok()?.tags.last().map(|tag| tag.at);
    told(s, s.ask_tags(Duration::ZERO, back.then(oldest).flatten()));
}

fn told(s: &Session, answered: Result<()>) {
    if let Err(e) = answered {
        eprintln!("{}: {e:#}. What is here was known before.", s.repo.full_name());
    }
}

fn list(asked: &Asked<'_>) -> Result<()> {
    let limit = asked.limit.map_or(Ok(50), str::parse).context("--limit takes a number")?;
    let sessions = if asked.all { every()? } else { vec![connect()?] };
    let back = sessions.len() == 1;
    let read: Vec<_> = std::thread::scope(|scope| {
        let read = |s| {
            spawn_scoped(scope, "tags", move || {
                ask(s, back);
                Session::tags(s)
            })
        };
        let reading: Vec<_> = sessions.iter().map(read).collect();
        let joined = |r: std::thread::ScopedJoinHandle<'_, _>| {
            r.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the read panicked")))
        };
        reading.into_iter().map(joined).collect()
    });
    let f = Filter::parse(asked.find.unwrap_or_default());
    let mut found: Vec<(&Session, &Tag, Option<&PullRequest>)> = Vec::new();
    for (s, tags) in sessions.iter().zip(&read) {
        match tags {
            Ok(tags) => found.extend(tags.found(&f).map(|(tag, pr)| (s, tag, pr))),
            Err(e) if asked.all => eprintln!("{}: {e:#}", s.repo.full_name()),
            Err(e) => bail!("{e:#}"),
        }
    }
    found.sort_by(|(_, a, _), (_, b, _)| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
    let all = found.len();
    found.truncate(limit);
    if all > found.len() {
        eprintln!("the {} newest of {all} tags: --limit N shows more", found.len());
    }
    if asked.json {
        let rows = found.iter().map(|(s, tag, pr)| tag_json(s, tag, *pr));
        return print_json(&rows.collect::<Vec<_>>());
    }
    if all == 0 {
        println!("{}", if asked.find.is_some() { "no tags match" } else { "no tags" });
    }
    let repo_w = found.iter().map(|(s, ..)| s.repo.repo.chars().count()).max().unwrap_or(0);
    let name_w = found.iter().map(|(_, tag, _)| tag.name.chars().count()).max().unwrap_or(0);
    for (s, tag, pr) in &found {
        if asked.all {
            print!("{:<repo_w$}  ", s.repo.repo);
        }
        let came = pr.map_or_else(|| tag.subject.clone(), named);
        println!("{:<name_w$}  {:<60}  {}", tag.name, truncate(&came, 60), when::ago(&when::stamp(tag.at)));
    }
    Ok(())
}

/// Every repository on the list that has a clone.
fn every() -> Result<Vec<Session>> {
    let cfg = Config::load()?;
    let mut sessions = Vec::new();
    for listed in repositories(&cfg).iter().filter(|l| l.place != Place::Hidden) {
        let opened = match listed.path {
            Some(_) => open_listed(&cfg, listed),
            None => Err(anyhow::anyhow!("not cloned here, and tags are read from a clone")),
        };
        match opened {
            Ok(session) => sessions.push(session),
            Err(e) => eprintln!("{}: {e:#}", listed.repo.full_name()),
        }
    }
    Ok(sessions)
}

fn named(pr: &PullRequest) -> String {
    format!("#{} {}", pr.id, pr.title)
}

fn tag_json(s: &Session, tag: &Tag, pr: Option<&PullRequest>) -> Value {
    json!({
        "tag": tag.name,
        "repository": s.repo.full_name(),
        "at": when::stamp(tag.at),
        "commit": tag.commit,
        "subject": tag.subject,
        "pr": pr.map(pr_json),
    })
}

fn pr_json(pr: &PullRequest) -> Value {
    json!({ "id": pr.id, "title": pr.title, "author": pr.author, "url": pr.url })
}

fn one(name: &str, from: Option<&str>, json: bool) -> Result<()> {
    let s = connect()?;
    ask(&s, true);
    let is_tag = |name: &str| s.tags().map(|tags| tags.tag(name).is_some());
    let from = match from {
        Some(from) if is_tag(from)? => Some(Other::Tag(from.into())),
        Some(from) => Some(Other::Branch(from.into())),
        None => None,
    };
    let detail = s.load_tag(name, from.as_ref())?;
    if json {
        return print_json(&detail_json(&s, &detail));
    }
    print!("{}", said(&detail));
    Ok(())
}

fn said(d: &TagDetail) -> String {
    let mut lines = vec![match &d.tagged {
        Some(Tagged { by: Some(by), at, .. }) => {
            format!("{}, tagged by {by} {}", d.tag.name, when::ago(&when::stamp(*at)))
        }
        _ => format!("{}, a commit of {}", d.tag.name, when::ago(&when::stamp(d.tag.at))),
    }];
    lines.push(commit(&d.commit));
    lines.extend(d.pr.as_ref().map(named));
    if let Some(message) = d.tagged.as_ref().map(|t| t.message.trim()).filter(|m| !m.is_empty()) {
        lines.push(String::new());
        lines.extend(message.lines().map(str::to_string));
    }
    let Some(apart) = &d.apart else { return lines.join("\n") + "\n" };
    let (tag, other) = (&d.tag.name, apart.other.name());
    lines.push(String::new());
    if apart.prs.is_empty() && apart.alone_in_all == 0 {
        lines.push(format!("{tag} has nothing that {other} does not have"));
    }
    if apart.lacks > 0 {
        let n = apart.lacks;
        lines.push(format!("{other} has {n} commit{} that {tag} does not have", plural(n)));
    }
    if !apart.prs.is_empty() {
        lines.push(format!("Pull requests that {other} does not have ({}):", apart.prs.len()));
        let part = |b: &Brings| if b.whole { "" } else { " (in part)" };
        lines.extend(apart.prs.iter().map(|b| format!("  {}{}  [{}]", named(&b.pr), part(b), b.pr.author)));
    }
    if apart.alone_in_all > 0 {
        lines.push(format!("Commits without a pull request ({}):", apart.alone_in_all));
        lines.extend(apart.alone.iter().map(|c| format!("  {}", commit(c))));
        if apart.alone_in_all > apart.alone.len() {
            lines.push(format!("  the {NAMED} newest of {}", apart.alone_in_all));
        }
        lines.extend(apart.known_since.map(crate::change::merged_known));
    }
    lines.join("\n") + "\n"
}

fn commit(c: &Commit) -> String {
    format!("{} {}  [{}]", c.short(), c.message.subject, c.author)
}

fn detail_json(s: &Session, d: &TagDetail) -> Value {
    let mut out = tag_json(s, &d.tag, d.pr.as_ref());
    out["tagged_by"] = json!(d.tagged.as_ref().and_then(|t| t.by.as_ref()));
    out["message"] = json!(d.tagged.as_ref().map(|t| &t.message));
    out["different"] = json!(d.apart.as_ref().map(|apart| {
        let prs = apart.prs.iter().map(|b| {
            let mut pr = pr_json(&b.pr);
            pr["whole"] = json!(b.whole);
            pr
        });
        let commit =
            |c: &Commit| json!({ "commit": c.sha, "subject": c.message.subject, "author": c.author });
        json!({
            "from": apart.other.name(),
            "from_is": if matches!(apart.other, Other::Tag(_)) { "tag" } else { "branch" },
            "prs": prs.collect::<Vec<_>>(),
            "commits": apart.alone.iter().map(commit).collect::<Vec<_>>(),
            "commits_in_all": apart.alone_in_all,
            "commits_only_there": apart.lacks,
            "merged_known_since": apart.known_since.filter(|at| *at > 0).map(when::stamp),
            "merged_known": apart.known_since.is_none(),
        })
    }));
    out
}

fn holding(pr: &str, json: bool) -> Result<()> {
    let id = murdock_core::session::pull_request_number(pr).context("--pr takes a number")?;
    let s = connect()?;
    told(&s, s.ask_origin_tags(Duration::ZERO));
    let pr = super::stack::said(s.pr_or_last(id)?);
    let tags = s.tags_of(&pr)?;
    if json {
        return print_json(&tags);
    }
    if tags.is_empty() {
        let why = if pr.state == PrState::Merged { "in no tag" } else { "not merged, so in no tag" };
        println!("#{id} is {why}");
    }
    for tag in tags {
        println!("{tag}");
    }
    Ok(())
}
