//! A pull request's title and description where the new one may wait for the push (`review::words`).

use super::{
    Args,
    host::{print_field, say_left_here},
    safe::Plan,
    stack::print_json,
};
use crate::session::Session;
use anyhow::Result;
use murdock_core::{
    brand::CLI,
    forge::{Comment, PullRequest},
    review::words::{self, BOTH, Edit, Seen, Unsent, Waits, Wrote},
    stack::PrField,
};

pub(super) fn of(s: &Session, pr: &PullRequest) -> Result<Option<Unsent>> {
    match s.review_git() {
        Ok(git) => words::unsent(&git, s.forge.as_ref(), pr),
        Err(_) => Ok(None),
    }
}

/// Title and description as they stand here.
pub(super) fn stand<'a>(unsent: Option<&'a Unsent>, pr: &'a PullRequest) -> (&'a str, &'a str) {
    let of = |field, host: &'a str| unsent.and_then(|u| u.of(field)).map_or(host, |w: &Waits| &w.text);
    (of(PrField::Title, &pr.title), of(PrField::Description, &pr.description))
}

/// On stderr: what was asked for is the text.
pub(super) fn note(u: &Unsent) {
    eprintln!("{} See both with `{CLI} pr {} waiting`", u.says(), u.id);
}

pub(super) fn add_json(all: &mut serde_json::Value, u: &Unsent) {
    for field in BOTH {
        if let Some(w) = u.of(field) {
            all[field.label()] = w.text.clone().into();
        }
    }
    all["waiting"] = json(u);
}

fn json(u: &Unsent) -> serde_json::Value {
    serde_json::json!({ "id": u.id, "says": u.says(), "title": u.title, "description": u.description })
}

pub(super) fn print(s: &Session, pr: &PullRequest, field: PrField, as_json: bool) -> Result<()> {
    let unsent = of(s, pr)?;
    let (title, description) = stand(unsent.as_ref(), pr);
    let text = if field == PrField::Title { title } else { description };
    let waits = unsent.as_ref().filter(|u| u.of(field).is_some());
    let mut about = serde_json::json!({ "id": pr.id });
    if let Some(u) = waits {
        about["waiting"] = json(u);
    }
    print_field(field.label(), text, about, as_json)?;
    if let Some(u) = waits.filter(|_| !as_json) {
        note(u);
    }
    printed(s, pr, unsent.as_ref(), field)
}

/// Notes which text a command printed: the next one written here was written on that.
pub(super) fn printed(s: &Session, pr: &PullRequest, unsent: Option<&Unsent>, field: PrField) -> Result<()> {
    let Ok(git) = s.review_git() else { return Ok(()) };
    let stands = unsent.map_or_else(|| words::on_host(pr, field), |u| u.stands(pr, field));
    words::printed(&git, s.forge.as_ref(), pr.id, field, stands)
}

pub(super) fn write(s: &Session, id: u64, field: PrField, text: &str, now: bool) -> Result<()> {
    let (git, forge) = (s.review_git()?, s.forge.as_ref());
    let (cwd, read) = (std::env::current_dir()?, words::last_printed(&git, forge, id, field)?);
    let read: Vec<&str> = read.as_deref().into_iter().collect();
    let edit = Edit { field, text, read: &read, now, cwd: &cwd };
    // Said as each goes up: an upload cannot be taken back, even when a later one fails.
    let wrote = words::write(&git, forge, id, &edit, &mut |f| match f.new {
        true => println!("sent {} to the host: {}", f.name, f.url),
        false => println!("{} was sent before: {}", f.name, f.url),
    })?;
    let stands = match &wrote {
        Wrote::Sent { pr, .. } | Wrote::Same(pr) => words::on_host(pr, field),
        Wrote::Waits(u) => u.of(field).map_or(text, |w| &w.text),
    };
    words::printed(&git, forge, id, field, stands)?;
    match &wrote {
        Wrote::Sent { pr, .. } | Wrote::Same(pr) => {
            println!("#{id}: {} saved — {}", field.label(), pr.title);
            if field == PrField::Description {
                say_left_here(pr.written());
            }
        }
        Wrote::Waits(u) => {
            println!("{}", wrote.says(id, field));
            if u.changed() {
                println!(
                    "Read both with `{CLI} pr {id} waiting`, then ask whoever it is for which one stays"
                );
                anyhow::ensure!(!now, "the new {} of #{id} was saved here and not sent", field.label());
            } else {
                println!("`{CLI} pr {id} waiting send` sends it now");
            }
        }
    }
    Ok(())
}

/// Notes which of my comments a command printed, as `printed` does. One that cannot be noted is no reason to fail.
pub(super) fn printed_comments<'a>(s: &Session, id: u64, all: impl IntoIterator<Item = &'a Comment>) {
    let Ok(git) = s.review_git() else { return };
    if let Err(e) = words::printed_comments(&git, s.forge.as_ref(), id, all) {
        tracing::warn!(target: "murdock::library", "#{id}: the comments printed are not noted: {e:#}");
    }
}

pub(super) fn rewrite_comment(s: &Session, id: u64, comment: u64, text: &str) -> Result<Comment> {
    let forge = s.forge.as_ref();
    let git = s.review_git().ok();
    let read =
        git.as_ref().map(|g| words::last_printed_comment(g, forge, id, comment)).transpose()?.flatten();
    let was = read.as_deref().map_or(words::Was::Unread, words::Was::Read);
    // Where nobody read it, nothing is written.
    let text = match &read {
        Some(was) => s.with_pictures_up(text, was)?,
        None => text.to_string(),
    };
    let done = words::rewrite_comment(forge, id, comment, was, &text);
    let changed = match done {
        Ok(c) => {
            printed_comments(s, id, [&c]);
            return Ok(c);
        }
        Err(e) => e,
    };
    let Some(now) = changed.downcast_ref::<words::CommentChanged>().map(|c| c.now.clone()) else {
        return Err(changed);
    };
    let one = forge.comments(id)?.into_iter().find(|c| c.id == comment);
    printed_comments(s, id, &one.map(|c| Comment { body: now, ..c }));
    Err(changed.context(format!("[{comment}] was not saved; the same command again writes over it")))
}

pub(super) fn show(s: &Session, id: u64, as_json: bool) -> Result<()> {
    let pr = now(s, id)?;
    let unsent = of(s, &pr)?;
    BOTH.into_iter().try_for_each(|field| printed(s, &pr, unsent.as_ref(), field))?;
    if as_json {
        return print_json(&unsent.as_ref().map(json));
    }
    let Some(u) = unsent else {
        println!("#{id}: no text waits here");
        return Ok(());
    };
    println!("{}", u.says());
    lines(&u, |_| true).iter().for_each(|l| println!("{l}"));
    Ok(())
}

/// The host's text and the one here, line for line, `-` before what only the host has and `+` before what is new.
fn lines(u: &Unsent, which: impl Fn(&Waits) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for (field, w) in BOTH.iter().filter_map(|f| Some((f, u.of(*f)?))).filter(|(_, w)| which(w)) {
        out.extend([String::new(), format!("{} (- on the host, + here)", field.label())]);
        for row in w.beside() {
            match row.differs() {
                false => out.extend(row.mine.map(|l| format!("  {l}"))),
                true => {
                    out.extend(row.host.map(|l| format!("- {l}")));
                    out.extend(row.mine.map(|l| format!("+ {l}")));
                }
            }
        }
    }
    out
}

fn now(s: &Session, id: u64) -> Result<PullRequest> {
    s.forge.invalidate_pr(id);
    super::host::read_pr(s, id)
}

fn seen(u: &Unsent, which: impl Fn(&Waits) -> bool) -> Vec<Seen<'_>> {
    let both = BOTH.into_iter().filter_map(|field| Some((field, u.of(field)?)));
    both.filter(|(_, w)| which(w)).map(|(field, w)| Seen { field, mine: &w.text, host: &w.host }).collect()
}

/// Sends it before the push. Over a text that somebody changed only with a yes to both as they are.
pub(super) fn send(s: &Session, id: u64, args: &Args) -> Result<()> {
    let (git, forge) = (s.review_git()?, s.forge.as_ref());
    let pr = now(s, id)?;
    let Some(u) = of(s, &pr)? else {
        println!("#{id}: no text waits here");
        return Ok(());
    };
    let went = if u.changed() && args.on("--over") {
        let mut plan = Plan::new();
        plan.say(u.says());
        lines(&u, |w| w.changed).into_iter().for_each(|l| {
            plan.say(l);
        });
        if !plan.ask(args, "Put the text from here in its place?")? {
            return Ok(());
        }
        match words::use_mine(&git, forge, &pr, &seen(&u, |w| w.changed))? {
            None => words::send(&git, forge, id)?,
            went => went,
        }
    } else {
        words::send(&git, forge, id)?
    };
    went.iter().flat_map(|w| w.lines()).for_each(|l| println!("{l}"));
    anyhow::ensure!(
        went.is_none_or(|w| w.stays.is_empty()),
        "not all of it was sent: `{CLI} pr {id} waiting send --over` puts the text from here in its place, after a yes"
    );
    Ok(())
}

pub(super) fn discard(s: &Session, id: u64, args: &Args) -> Result<()> {
    let git = s.review_git()?;
    let Some(u) = of(s, &now(s, id)?)? else {
        println!("#{id}: no text waits here");
        return Ok(());
    };
    let mut plan = Plan::new();
    plan.say(format!("Throws away the new {} of #{id} that waits here", u.what()));
    lines(&u, |_| true).into_iter().for_each(|l| {
        plan.say(l);
    });
    if plan.ask(args, "Throw it away?")? {
        words::discard(&git, s.forge.as_ref(), id, &seen(&u, |_| true))?;
        println!("#{id}: {} as on the host again", u.what());
    }
    Ok(())
}
