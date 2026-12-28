use anyhow::{Context as _, Result, bail};
use murdock_core::brand::CLI;
use murdock_core::forge::PrState;
use murdock_core::t3::{Resolve, Threads, Waited, send_wait};

use crate::session::connect;

pub(super) fn t3_cmd(args: &[String]) -> Result<()> {
    let usage = format!("usage: {CLI} t3 thread [BRANCH] | resolve TARGET");
    match args.first().map(String::as_str) {
        Some("thread") => thread(args.get(1).map(String::as_str)),
        Some("resolve") => resolve(args.get(1).map(String::as_str).context(usage)?),
        _ => bail!(usage),
    }
}

fn thread_of(s: &crate::session::Session, branch: &str) -> Result<murdock_core::t3::Thread> {
    let common = s.common_dir().context("no git directory")?;
    let threads = Threads::load([common.to_path_buf()]);
    threads.newest(common, branch).cloned().with_context(|| format!("no T3 Code thread made {branch} here"))
}

fn thread(branch: Option<&str>) -> Result<()> {
    let s = connect()?;
    let git = s.git()?;
    let branch = match branch {
        Some(b) => b.to_string(),
        None => git.current_branch()?,
    };
    let t = thread_of(&s, &branch)?;
    println!("{}", t.link);
    println!("{}", t.title);
    Ok(())
}

fn resolve(target: &str) -> Result<()> {
    let s = connect()?;
    let git = s.git()?;
    let (branch, onto) = branch_and_onto(&s, target)?;
    git.fetch_branch("origin", &onto).ok();
    let onto_tip = git.rev_parse(&git.newest(&onto))?;
    if git.is_ancestor(&onto_tip, &branch) {
        println!("{branch} already holds {onto}'s tip; nothing to resolve");
        return Ok(());
    }
    let worktree = git
        .worktree_of(&branch)?
        .or_else(|| {
            (git.current_branch().ok().as_deref() == Some(branch.as_str())).then(|| git.root().to_path_buf())
        })
        .with_context(|| format!("{branch} is not checked out anywhere for a thread to rebase it"))?;
    let thread = thread_of(&s, &branch)?;
    let job = Resolve {
        branch: branch.clone(),
        onto: onto.clone(),
        onto_tip: onto_tip.clone(),
        worktree,
        target: target.to_string(),
    };
    println!("sending to the T3 thread \"{}\": {}", thread.title, thread.link);
    println!("waiting for {branch} to hold {onto} at {}", murdock_core::git::twelve(&onto_tip));
    let waited = send_wait(&thread.id, &job.prompt()).with_context(|| format!("in {}", thread.link))?;
    let reply = replied(waited, &thread.link)?;
    println!("{}", reply.trim());
    println!("{}", resolved(git.is_ancestor(&onto_tip, &branch), &reply, &branch, &onto, &thread.link)?);
    Ok(())
}

fn replied(waited: Waited, link: &str) -> Result<String> {
    match waited {
        Waited::Asking(said) => {
            println!("{said}");
            bail!("the thread is waiting for an answer: {link}")
        }
        Waited::Replied(reply) => Ok(reply),
    }
}

/// The last line `resolve` prints, which is all the app shows: on success with the reply's
/// confidence line, and on failure with the files it gave up on (or its last lines) and the thread.
fn resolved(moved: bool, reply: &str, branch: &str, onto: &str, link: &str) -> Result<String> {
    let lines: Vec<&str> = reply.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if moved {
        let done = format!("{branch} is on {onto}: rebased by the thread, not pushed");
        return Ok(match lines.iter().rev().find(|l| l.starts_with("Confidence")) {
            Some(c) => format!("{done} · {c}"),
            None => done,
        });
    }
    let aborted: Vec<&str> =
        lines.iter().copied().filter(|l| l.starts_with(['-', '*']) && l.contains("aborted")).collect();
    let why = match aborted.is_empty() {
        true => lines[lines.len().saturating_sub(3)..].join(" "),
        false => aborted.join(" "),
    };
    bail!("the thread finished and {branch} is not on {onto}: {why} · {link}")
}

fn branch_and_onto(s: &crate::session::Session, target: &str) -> Result<(String, String)> {
    let id = murdock_core::session::pull_request_number(target);
    if let Some(id) = id {
        let pr = s.forge.get_pr(id)?;
        return Ok((pr.branch_here()?.to_string(), pr.destination_branch));
    }
    if let Some((base, branch)) = target.split_once("...") {
        return Ok((branch.to_string(), base.to_string()));
    }
    let pr = s
        .forge
        .pr_for_branch(target)?
        .filter(|p| p.state == PrState::Open)
        .with_context(|| format!("{target} has no open pull request to say what it goes onto"))?;
    Ok((pr.source_branch, pr.destination_branch))
}

#[cfg(test)]
mod tests {
    use super::{Waited, replied, resolved};

    #[test]
    fn a_thread_that_asks_back_is_no_wrong_call() {
        let asks = replied(Waited::Asking("Which one?".into()), "t3://x").unwrap_err();
        assert!(asks.to_string().ends_with("t3://x") && !asks.is::<crate::cli::safe::Misuse>());
    }

    #[test]
    fn resolve_goes_by_whether_the_branch_moved() {
        let done =
            "- `a.rs`: resolved, both sides kept.\n\nConfidence 4/10 · risk high: two rewrites of merge().";
        let ok = resolved(true, done, "b", "main", "t3://x").unwrap();
        assert_eq!(
            ok,
            "b is on main: rebased by the thread, not pushed · Confidence 4/10 · risk high: two rewrites of merge()."
        );
        let gave_up =
            "I aborted.\n\n- `a.rs`: aborted. main deleted it on purpose.\n\nConfidence 10/10 · risk low.";
        let e = resolved(false, gave_up, "b", "main", "t3://x").unwrap_err().to_string();
        assert_eq!(
            e,
            "the thread finished and b is not on main: - `a.rs`: aborted. main deleted it on purpose. · t3://x"
        );
        let e = resolved(false, "", "b", "main", "t3://x").unwrap_err().to_string();
        assert!(e.contains("b is not on main") && e.ends_with("t3://x"), "{e}");
    }
}
