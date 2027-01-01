use super::{
    Args,
    host::pr_number,
    safe::{self, confirm_rewrite, kept},
    workspace::{git, live},
};
use crate::session::{Down, Session, connect, git_alone};
use anyhow::Context as _;
use anyhow::{Result, bail, ensure};
use murdock_core::config::SyncHow;
use murdock_core::config::{Commits, Config};
use murdock_core::{
    brand::{CLI, NAME},
    cli,
    forge::{Forge, PrState, ProviderKind, PullRequest, local::LocalForge, objection, stack_order},
    git::{Git, NO_ORIGIN, journal::Recording, twelve},
    link::Which,
    session::pull_request_number,
    setup::here::Here,
    stack::{
        BranchInfo, BranchState, BranchStatus, PutsBack, Restacked, Store, Submitted, Take, Unpicked, Yes,
        branch_states, cleanup,
        decline::{self, First, Picks},
        deed::Deed,
        delete_seen, fold, guard_rebase, hop, local_prs, merge, opening, parent_gone, placed,
        plan::{self, Moved, Pin, Plan, brings_and_drops},
        pr_of, pr_text, pull_as, pull_drops, pull_remote, pull_trunk, push_chain, push_chains, rename,
        residue, restack_explain, restack_seen, reused,
        said::{Landed, submodules},
        stack_of, stale_below, stays, submit_all_as, submit_named, submit_onto, submit_stack, sync_agreed,
        to_adopt, track, track_known, trunk_ahead, unasked_note, untrack, untracked_onto,
    },
};

pub(super) fn track_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let title = args.val("--title").map(|t| t.trim().to_string());
    let description = args.val("--description-file").map(super::typed::text_in).transpose()?;
    let (s, git) = moving(rec)?;
    let branch = git.current_branch()?;
    let parent = match args.word(0) {
        Some(p) => p.to_string(),
        None => git.trunk()?,
    };
    use murdock_core::stack::{PrField, open_as, set_pr_text};
    let writes = [title.as_ref().map(|_| PrField::Title), description.as_ref().map(|_| PrField::Description)];
    let writes: Vec<PrField> = writes.into_iter().flatten().collect();
    if !writes.is_empty() {
        super::host::only_local(git, s.forge.as_ref(), &branch, &writes)?;
    }
    let left = parent_gone(git, Some(s.forge.as_ref()), &Store::load(git)?, &branch)?;
    let t = track_known(git, Some(s.forge.as_ref()), &branch, &parent)?;
    println!("{branch} stacked on {parent} (base {})", &t.base[..12.min(t.base.len())]);
    if let Some(gone) = left {
        match t.base == gone.base {
            true => println!(
                "only its own commits are counted; `{CLI} restack` puts them on {parent} as it is now"
            ),
            false => println!("the commits it has of {} came along; `{CLI} diff` shows them", gone.parent),
        }
    }
    if let Ok(thread) = std::env::var(murdock_core::t3::THREAD_ENV).map(|t| t.trim().to_string())
        && !thread.is_empty()
        && let Err(e) = murdock_core::t3::record_built(git.git_common_dir(), &branch, &thread)
    {
        tracing::warn!(target: "murdock::t3", "noting the T3 thread of {branch}: {e:#}");
    }
    let titled = match title {
        Some(title) => {
            set_pr_text(git, &branch, &parent, PrField::Title, &title)?;
            println!("title: {title}");
            true
        }
        None => false,
    };
    let described = match description {
        Some(d) => {
            let before = Store::load(git)?.branches.get(&branch).and_then(|t| t.description.clone());
            let d = super::host::media_in(git, &branch, before.as_deref(), &d)?;
            set_pr_text(git, &branch, &parent, PrField::Description, &d)?;
            println!("description: {} lines", d.lines().count());
            true
        }
        None => false,
    };
    // An open one has the words it has at the host.
    let open = || {
        git.remote_tip("origin", &branch).is_some()
            && matches!(open_as(git, s.forge.as_ref(), &branch), Ok(Some(_)))
    };
    if !described && !open() {
        write_text_hint(&branch, titled);
    }
    match murdock_core::unpicked::note(git, &branch) {
        Ok(Some(u)) => println!(
            "{NAME} does not read {} yet, so this local pull request is not in its list; the list offers to track it",
            u.name()
        ),
        Ok(None) => {}
        Err(e) => tracing::warn!(target: "murdock::ui", "noting an unpicked repository: {e:#}"),
    }
    Ok(())
}

pub(super) fn write_text_hint(branch: &str, titled: bool) {
    if titled {
        println!(
            "the description is still the commits': write it the way `{CLI} pr conventions` says, \
             then `{CLI} pr {branch} description edit --file FILE` (next time, pass `--description-file FILE` \
             to `{CLI} track`)"
        );
        return;
    }
    println!(
        "title and description are still the commits': write them the way `{CLI} pr conventions` \
         says, then `{CLI} pr {branch} title edit TEXT` and `{CLI} pr {branch} description edit --file FILE` \
         (next time, pass them to `{CLI} track --title TEXT --description-file FILE`)"
    );
}

pub(super) fn untrack_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let (_, git) = moving(rec)?;
    let branch = match args.word(0) {
        Some(b) => b.to_string(),
        None => git.current_branch()?,
    };
    untrack(git, &branch)?;
    println!("{branch} untracked: no longer a local pull request; the branch stays");
    Ok(())
}

pub(super) fn stack_cmd(args: &Args) -> Result<()> {
    let (s, git) = git()?;
    let branch = git.branch_here()?;
    let mut store = Store::load(&git)?;
    let followed = placed::hear_of(&git, s.forge.as_ref(), &mut store, &branch);
    let entries = stack_of(&git, &store, &branch)?;
    if args.on("--json") {
        let rows: Vec<_> = entries
            .iter()
            .map(|e| {
                serde_json::json!({ "branch": e.branch, "parent": e.parent, "parent_gone": e.parent_gone,
                    "needs_restack": e.needs_restack, "current": e.current,
                    "link": s.place.url(&Which::Branch(e.branch.clone())) })
            })
            .collect();
        return print_json(&rows);
    }
    if entries.is_empty() {
        println!("{branch} is not tracked; `{CLI} track [PARENT]` to stack it");
        return Ok(());
    }
    let root = &entries[0].parent;
    let of_root = match *root == git.trunk()? {
        _ if entries[0].parent_gone => "  (gone)",
        true => "",
        false if store.is_tracked(root) => "  (a base: a stack ends here)",
        false => "  (not tracked)",
    };
    println!("{root}{of_root}");
    for (i, e) in entries.iter().enumerate() {
        println!(
            "{}└ {}{}{}",
            "  ".repeat(i),
            e.branch,
            if e.current { "  ←" } else { "" },
            if e.needs_restack { "  (needs restack)" } else { "" }
        );
    }
    followed.iter().for_each(|f| println!("{f}"));
    if let Some(gone) = parent_gone(&git, Some(s.forge.as_ref()), &store, &entries[0].branch)? {
        println!("{}", gone.says(&entries[0].branch));
    }
    Ok(())
}

pub(super) fn restack_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let (s, git) = moving(rec)?;
    let explain = args.on("--explain");
    let branch = match args.word(0) {
        Some(b) => b.to_string(),
        None => git.branch_here()?,
    };
    if explain {
        let mut would = restack_explain(git, Some(s.forge.as_ref()), &branch)?;
        let stays = matches!(would, Restacked::Left { .. });
        if stays {
            print_restacked(&would);
        }
        would.deleted_above(&branch);
        return match would {
            Restacked::Done(_) => {
                if !stays {
                    println!("{branch}: applies cleanly");
                }
                for line in brings_and_drops(git, s.forge.as_ref(), &branch)? {
                    println!("{line}");
                }
                say_stale_below(git, &branch);
                Ok(())
            }
            Restacked::Left { .. } => anyhow::bail!("not all of it would be restacked; see above"),
            other => {
                print_restacked(&other);
                anyhow::bail!("{branch} does not apply cleanly yet")
            }
        };
    }
    guard_rebase(git)?;
    if let Some(parent) = to_adopt(git, s.forge.as_ref(), &branch)? {
        // One that would stop leaves it as it was, not tracked either.
        let first = restack_explain(git, Some(s.forge.as_ref()), &branch)?;
        if matches!(first, Restacked::Conflict(_) | Restacked::Busy { .. }) {
            print_restacked(&first);
            anyhow::bail!("nothing was changed");
        }
        track(git, &branch, &parent)?;
        println!("tracked {branch} on {parent}, where its pull request goes");
    }
    placed::follow(git, s.forge.as_ref(), &branch)?.iter().for_each(|f| println!("{f}"));
    // What it says came under the branch is what was there when it ran, or it does not run.
    let seen = Pin::of(git, &branch, None)?;
    let under = brings_and_drops(git, s.forge.as_ref(), &branch).unwrap_or_default();
    let (mut r, unasked) = match restack_seen(git, Some(s.forge.as_ref()), &branch, &seen) {
        Err(e) if e.is::<Moved>() => {
            brings_and_drops(git, s.forge.as_ref(), &branch)
                .unwrap_or_default()
                .iter()
                .for_each(|line| println!("{line}"));
            return Err(e);
        }
        r => r?,
    };
    print_restacked(&r);
    if matches!(&r, Restacked::Done(_) | Restacked::Left { .. }) {
        under.iter().for_each(|line| println!("{line}"));
        unasked.iter().for_each(|why| println!("{}", unasked_note(why)));
    }
    // Said above, and no failure.
    r.deleted_above(&branch);
    match r {
        Restacked::Done(_) => {
            say_stale_below(git, &branch);
            Ok(())
        }
        Restacked::Left { .. } => anyhow::bail!("not all of it was restacked; see above"),
        _ => anyhow::bail!("nothing was changed"),
    }
}

fn say_stale_below(git: &Git, branch: &str) {
    if let Ok(Some(low)) = stale_below(git, branch) {
        println!(
            "{low}, under {branch}, needs a restack: `{CLI} restack {low}` moves it and everything on it"
        );
    }
}

fn print_restacked(r: &Restacked) {
    match r {
        Restacked::Done(done) if done.is_empty() => println!("nothing to restack"),
        Restacked::Done(done) => println!("restacked {}", done.join(", ")),
        Restacked::Busy { branch, why } => println!("{branch} {why}; nothing was changed"),
        Restacked::Left { done, left } => {
            if !done.is_empty() {
                println!("restacked {}", done.join(", "));
            }
            println!("{}", murdock_core::stack::left_reason(left, "restack"));
        }
        Restacked::Conflict(c) => println!("{}", c.brief),
    }
}

fn at(git: &Git, branch: &str) -> String {
    git.rev_parse(branch).map(|sha| format!(" at {}", twelve(&sha))).unwrap_or_default()
}

fn say_plan(said: &mut safe::Plan, plan: &Plan, git: &Git, branches: &[String]) -> Result<()> {
    for step in &plan.steps {
        said.say(format!("- {step}"));
    }
    for note in &plan.notes {
        said.say(format!("  {note}"));
    }
    if plan.blocked.is_none() {
        for b in branches.iter().filter(|b| git.branch_exists(b)) {
            said.say(format!("  {b} is{}", at(git, b)));
        }
    }
    if let Some(why) = &plan.blocked {
        bail!("{why}");
    }
    Ok(())
}

pub(super) fn print_json(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

pub(super) fn create_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let (name, message) = (args.need(0)?, args.val("--message"));
    let git = kept(rec)?;
    let parent = hop::create(git, name, message)?;
    println!("{name} stacked on {parent}, checked out");
    Ok(())
}

pub(super) fn step_cmd(step: hop::Step, rec: Option<&Recording>, args: &Args) -> Result<()> {
    let git = kept(rec)?;
    let from = git.current_branch()?;
    let to = hop::toward(&Store::load(git)?, &from, step, args.word(0))?;
    if to == from {
        println!("already on {to}");
        return Ok(());
    }
    hop::go(git, &to)?;
    println!("{from} → {to}");
    Ok(())
}

pub(super) fn pull_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let git = kept(rec)?;
    let branch = match args.word(0) {
        Some(b) => b.to_string(),
        None => git.current_branch()?,
    };
    if branch == git.trunk()? {
        ensure!(
            !args.on("--theirs") && !args.on("--dry-run"),
            "{branch} is trunk, which a pull only fast-forwards"
        );
        pull_trunk(git, &branch)?;
        println!("{branch} is up to date with origin");
        return Ok(());
    }
    let s = connect()?;
    if !args.on("--theirs") {
        // A code is a yes to its own plan alone, which is read first.
        if args.on("--dry-run") || safe::must_ask() {
            reused::hear(git, &branch)?;
            return match stays(git, &branch)? {
                Some(why) => {
                    println!("{why}");
                    Ok(())
                }
                None => on_top(git, s.forge.as_ref(), &branch, args),
            };
        }
        let drops = pull_drops(git, s.forge.as_ref(), &branch);
        let done = pull_remote(git, &branch);
        let apart = || {
            plan::pull(git, s.forge.as_ref(), &branch)
                .is_ok_and(|p| p.keeps.is_some_and(|k| k.take == Some(Take::Theirs)))
        };
        match done {
            Err(why) if why.is::<Unpicked>() => return on_top(git, s.forge.as_ref(), &branch, args),
            Err(why) if apart() => bail!("{why:#}. `{CLI} pull {branch} --theirs` gets only theirs"),
            done => {
                println!("{}", done?);
                drops?.iter().for_each(|line| println!("{line}"));
            }
        }
        return Ok(());
    }
    reused::hear(git, &branch)?;
    let plan = plan::pull_as(git, s.forge.as_ref(), &branch, Some(Take::Theirs))?;
    if plan.keeps.is_some() || safe::must_ask() || args.on("--dry-run") {
        let mut said = safe::Plan::new();
        say_plan(&mut said, &plan, git, std::slice::from_ref(&branch))?;
        if !said.ask(args, &format!("Get only theirs into {branch}?"))? {
            return Ok(());
        }
    }
    println!("{}", pull_as(git, &branch, Some(Take::Theirs), plan.shown()?)?);
    Ok(())
}

/// Mine stay on theirs, once a person has read what nobody can say of them.
fn on_top(git: &Recording, forge: &dyn Forge, branch: &str, args: &Args) -> Result<()> {
    let plan = plan::pull_as(git, forge, branch, Some(Take::Both))?;
    let mut said = safe::Plan::new();
    if plan.keeps.is_some_and(|k| k.renames) {
        said.say(format!(
            "`{CLI} rename {branch} NEW` gives mine a name of its own and leaves theirs alone. Or:"
        ));
    }
    say_plan(&mut said, &plan, git, &[branch.to_string()])?;
    if plan.keeps.is_some() {
        said.say(format!("  `{CLI} pull {branch} --theirs` gets only theirs"));
    }
    if said.ask(args, &format!("Pull {branch} and keep mine?"))? {
        println!("{}", pull_as(git, branch, Some(Take::Both), plan.shown()?)?);
    }
    Ok(())
}

pub(super) fn delete_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let branch = args.need(0)?;
    let (s, git) = moving(rec)?;
    if !git.branch_exists(branch) {
        bail!("no local branch {branch}");
    }
    let mut said = safe::Plan::new();
    let plan = plan::delete(git, s.forge.as_ref(), branch)?;
    say_plan(&mut said, &plan, git, &[branch.to_string()])?;
    if said.ask(args, &format!("Delete {branch}?"))? {
        let seen = plan.pin.as_ref().and_then(|p| p.here(branch));
        println!("{}", delete_seen(git, s.forge.as_ref(), branch, seen.map_or("", String::as_str))?);
    }
    Ok(())
}

/// `rename [BRANCH] NEW [--replace-pr] [--yes]`: the branch and what the stack keeps under its
/// name. One only this machine has is renamed at once, and `undo` takes it back; one origin has
/// asks first, since the host keeps what it is told, and one with an open pull request also needs
/// `--replace-pr` (`stack::rename`).
pub(super) fn rename_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let git = kept(rec)?;
    let (from, to) = match args.words().as_slice() {
        [to] => (git.current_branch().context("nothing is checked out; name the branch")?, to.to_string()),
        words => (words[0].to_string(), words[1].to_string()),
    };
    let replace = args.on("--replace-pr");
    let session = if git.has_origin()? { Some(connect()) } else { None };
    let forge = session.as_ref().and_then(|s| s.as_ref().ok()).map(|s| s.forge.as_ref());
    let plan = rename::plan(git, forge, &from, &to).map_err(|e| match &session {
        Some(Err(why)) => e.context(format!("the host could not be reached: {why:#}")),
        _ => e,
    })?;
    let refused = plan.replaces().filter(|_| !replace);
    if plan.reaches_host() || refused.is_some() || safe::must_ask() || args.on("--dry-run") {
        let mut said = safe::Plan::new();
        for step in plan.steps() {
            said.say(format!("- {step}"));
        }
        for w in plan.warnings() {
            said.say(format!("  {w}"));
        }
        if let Some(pr) = refused {
            bail!(
                "{from} has #{} open, and no host lets a pull request change its branch; nothing was changed. \
                 Pass --replace-pr to close it and open it again from {to}, as above",
                pr.id
            );
        }
        if plan.reaches_host() {
            said.say(format!("  the host is told, so `{CLI} undo` cannot take it back"));
        }
        if !said.ask(args, &format!("Rename {from} to {to}?"))? {
            return Ok(());
        }
    }
    let done = plan.told(rename::run(git, forge, &plan, replace)?);
    for line in done.lines() {
        println!("{line}");
    }
    if done.is_partial() {
        bail!("the rename did not get to the end; see above");
    }
    Ok(())
}

fn moving(rec: Option<&Recording>) -> Result<(Session, &Recording)> {
    Ok((connect()?, kept(rec)?))
}

pub(super) fn fold_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let message = args.val("--message");
    let (s, git) = moving(rec)?;
    let branch = git.current_branch()?;
    let plan = fold::plan(git, s.forge.as_ref(), &branch).map_err(fold::tried)?;
    let mut said = safe::Plan::new();
    said.say(plan.describe());
    for c in &plan.commits {
        said.say(format!("  - {c}"));
    }
    if matches!(plan.shape, fold::Shape::Squash { .. }) {
        said.say(format!("message: {}", message.map_or_else(|| plan.message_text(), String::from)));
    }
    plan.costs().into_iter().chain(plan.says_where()).for_each(|c| said.say(c));
    plan.children.iter().for_each(|c| said.say(format!("{c} then sits on {}", plan.parent)));
    if plan.checked_out {
        said.say(format!("the checkout moves to {}", plan.parent));
    }
    said.say(format!("{branch} is at {}", twelve(&plan.tip)));
    // With nothing sent anywhere, undo brings all of it back.
    let free = !plan.asks() && !safe::must_ask() && !args.on("--dry-run");
    if !free && !said.ask(args, &format!("Fold {branch} into {}?", plan.parent))? {
        return Ok(());
    }
    let report = fold::run(git, s.forge.as_ref(), &plan, message)?;
    for line in report.lines() {
        println!("{line}");
    }
    if report.is_partial() {
        bail!("the fold did not get to the end; see above");
    }
    Ok(())
}

pub(super) fn clean_up_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let (s, git) = moving(rec)?;
    let store = Store::load(git)?;
    let infos = branch_states(git, s.forge.as_ref(), &store, &live(git))?;
    let status = murdock_core::stack::branch_status(git, s.forge.as_ref())?;
    let finished = residue(&infos, Some(&status));
    let mut stays = finished.theirs();
    for (stay, (b, pr)) in stays.iter_mut().zip(&finished.kept) {
        let merged = infos.iter().any(|i| i.branch == *b && i.state == BranchState::Merged);
        if merged && store.get(&pr.source_branch).is_some_and(|t| t.parent == *b) {
            stay.says.push_str(&format!(", and `{CLI} sync` offers to move it"));
        }
    }
    let all = cleanup::survey(git, s.forge.as_ref(), &finished.goes, stays)?;
    let named = args.words();
    for b in &named {
        if let Some(stay) = all.stays.iter().find(|s| s.branch == *b) {
            bail!("{}", stay.says);
        }
        if !all.goes.iter().any(|g| g.branch == *b) {
            bail!("{b} is no finished branch here; `{CLI} delete {b}` deletes one by its name");
        }
    }
    let picked = |g: &cleanup::Goes| match named.is_empty() {
        true => g.why.picked(),
        false => named.contains(&g.branch.as_str()),
    };
    let goes = all.goes.iter().any(&picked);
    let mut said = safe::Plan::new();
    let lines = clean_up_says(&all, &picked);
    if all.goes.is_empty() && all.stays.is_empty() {
        println!("nothing to clean up");
        return Ok(());
    }
    if !goes {
        lines.iter().for_each(|line| println!("{line}"));
        println!("nothing to clean up{}", if all.goes.is_empty() { "" } else { " unless you name it" });
        return Ok(());
    }
    lines.iter().for_each(|line| said.say(line));
    if !said.ask(args, "Delete these?")? {
        return Ok(());
    }
    let shown = all.shown(&picked);
    let mut flow = murdock_core::trace::Flow::start("clean-up", &status.trunk);
    let report = murdock_core::stack::clean_up_shown(git, s.forge.as_ref(), &shown)?;
    flow.set_steps(report.done.len(), shown.tips.len());
    flow.end(report.outcome());
    for line in report.lines() {
        println!("{line}");
    }
    Ok(())
}

/// The groups of the window, in its words.
fn clean_up_says(all: &cleanup::Survey, picked: &dyn Fn(&cleanup::Goes) -> bool) -> Vec<String> {
    let mut lines = all.says(picked).to_vec();
    let row = |g: &cleanup::Goes| {
        let pr = g.pr.map(|id| format!("#{id}, "));
        let kept = g.kept_in.as_ref().filter(|_| g.why != cleanup::Why::Merged);
        let kept = kept.map(|at| format!(", kept in {at}"));
        let day = g.date.get(..10).unwrap_or(&g.date);
        format!("{}{day}, at {}{}", pr.unwrap_or_default(), twelve(&g.tip), kept.unwrap_or_default())
    };
    for why in cleanup::Why::ALL {
        let group: Vec<_> = all.goes.iter().filter(|g| g.why == why).collect();
        let (goes, not): (Vec<_>, Vec<_>) = group.into_iter().partition(|g| picked(g));
        if !goes.is_empty() {
            lines.push(format!("{}:", why.title(&all.trunk)));
        }
        for g in goes {
            lines.push(format!("- {}: {}", plan::title::delete_branch(&g.branch), row(g)));
            lines.extend(all.beside(g).into_iter().map(|line| format!("    {line}")));
        }
        if !not.is_empty() {
            let how = format!("not deleted unless you name it: `{CLI} clean-up BRANCH…`");
            lines.push(format!("{}, {how}", why.title(&all.trunk)));
            for g in not {
                lines.push(format!("  {}: {}", g.branch, row(g)));
                lines.extend(all.beside(g).into_iter().map(|line| format!("    {line}")));
            }
        }
    }
    if !all.stays.is_empty() {
        lines.push("Stays:".into());
        lines.extend(all.stays.iter().map(|s| format!("  {}", s.says)));
    }
    lines
}

/// Why `merge` does not take `pr`: it goes by the branch, and this is not what the branch of that name stands for.
fn not_the_one(infos: &[BranchInfo], pr: &PullRequest) -> String {
    let (id, b) = (pr.id, &pr.source_branch);
    if pr.state != PrState::Open {
        return format!("#{id} is {} already", format!("{:?}", pr.state).to_lowercase());
    }
    let whose = if pr.is_strangers() { format!(" in {}'s own repository", pr.author) } else { String::new() };
    let here = match merge::row_of(infos, b).and_then(|i| i.pr.as_ref()) {
        Some(other) => format!("{b} here stands for #{}", other.id),
        None => format!("{b} here is another branch"),
    };
    format!("#{id} is from {b}{whose}, and {here}; nothing was merged. Merge #{id} on its page")
}

pub(super) fn merge_cmd(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let mut args = args.clone();
    while !merge_as_shown(rec, &args)? {
        // The yes was to the plan before.
        args = args.without("--yes");
    }
    Ok(())
}

/// False where the plan is another by the time it is agreed to: nothing ran, and the one there is now is to be asked.
fn merge_as_shown(rec: Option<&Recording>, args: &Args) -> Result<bool> {
    if args.word(0) == Some("setup") {
        return merge_setup(args).map(|()| true);
    }
    let again = args.on("--ask-again");
    let commits = commits_asked(args);
    let (s, git) = moving(rec)?;
    let prefs = Config::load().ok().and_then(|c| c.picked(&s.repo).and_then(|p| p.stack_merge.clone()));
    let asked = args.word(0).and_then(|t| t.parse::<u64>().ok());
    let asked = asked.map(|id| s.forge.get_pr(id)).transpose()?;
    let target = match &asked {
        Some(pr) => pr.source_branch.clone(),
        None => args.word(0).map_or_else(|| git.current_branch(), |t| Ok(t.to_string()))?,
    };
    let infos = branch_states(git, s.forge.as_ref(), &Store::load(git)?, &live(git))?;
    if let Some(pr) = asked.filter(|pr| !merge::stands_for(&infos, pr)) {
        bail!("{}", not_the_one(&infos, &pr));
    }
    let on = prefs.as_ref().is_some_and(|p| p.on);
    if merge::chain(&infos, &target).len() > 1 && !on {
        bail!(
            "{target} sits on other pull requests, and stack merges are not set up for {}. Run `{} merge setup` to see what the repository needs, and `{} merge setup edit --on` to turn them on — an agent shows the user what the first prints and asks before the second",
            s.repo.full_name(),
            cli!(),
            cli!()
        );
    }
    if commits == Some(Commits::One) && !on {
        bail!("stack merges are not set up here; turn them on with `{} merge setup edit --on` first", cli!());
    }
    let commits = if on {
        commits.or(prefs.as_ref().map(|p| p.commits)).unwrap_or(Commits::Every)
    } else {
        Commits::Every
    };
    let mut plan = merge::plan_as(git, s.forge.as_ref(), &infos, &target, commits)?;
    plan.keep = args.on("--keep-branches");
    let mut said = safe::Plan::new();
    for step in &plan.steps {
        let commits = match step.lands.len() {
            1 => step.lands[0].clone(),
            n => format!("{n} commits, {}", step.lands.first().cloned().unwrap_or_default()),
        };
        let mut facts = Vec::new();
        if !step.approvers.is_empty() {
            facts.push(format!("approved by {}", step.approvers.join(", ")));
        }
        facts.extend(objection(&step.objectors));
        if let Some((says, _)) = step.builds_said() {
            facts.push(says);
        }
        let facts = if facts.is_empty() { String::new() } else { format!(" · {}", facts.join(" · ")) };
        said.say(format!(
            "#{} {} at {} → {} ({commits}){facts}",
            step.pr,
            step.branch,
            twelve(&step.tip),
            step.onto
        ));
        if let Some(message) = plan.message(step) {
            said.say(format!("  as \"{message}\""));
        }
        if let Some(e) = plan.retargets(step) {
            said.say(format!("  {} first", e.will()));
        }
        if let Some(first) = plan.before_said(step) {
            said.say(format!("  {first}"));
            let others = step.restacks.iter().filter_map(|e| e.restacks());
            for b in others.filter(|b| !plan.steps.iter().any(|s| s.branch == *b)) {
                said.say(format!("    {b}{}", at(git, b)));
            }
        }
    }
    if let Some(note) = &plan.note {
        said.say(note);
    }
    if let Some(why) = plan.unbuilt_said() {
        said.say(why);
    }
    if let Some(stop) = &plan.stop {
        said.say(stop.describe());
        if stop.why == murdock_core::stack::merge::Why::NoFastForward {
            for (label, url) in &plan.settings {
                said.say(format!("  {label}: {url}"));
            }
        }
    }
    for w in &plan.waiting {
        let why = w.why.as_ref().map(|why| format!(", and then: {}", why.describe())).unwrap_or_default();
        match w.pr {
            Some(id) => said.say(format!("#{id} {} waits{why}", w.branch)),
            None => said.say(format!("{} waits", w.branch)),
        }
    }
    if plan.is_empty() {
        match &plan.stop {
            Some(stop) => bail!("nothing was merged: {}", stop.describe()),
            None => println!("nothing to merge"),
        }
        return Ok(true);
    }
    let n = plan.steps.len();
    said.say(format!(
        "{n} pull request{} would land on {} ({})",
        plural(n),
        plan.trunk,
        plan.strategy.label()
    ));
    let after = murdock_core::stack::effect::after_plan(git, s.forge.as_ref(), &infos, &plan)?;
    said.say(plan.promise(&after));
    if !after.effects.is_empty() {
        said.say("then:");
    }
    for e in &after.effects {
        use murdock_core::stack::effect::Effect;
        let at = match e {
            // The commit is the branch's, not what the pull request has.
            Effect::Restack { pr: Some(_), branch, .. } => format!(" ({branch}{})", at(git, branch)),
            Effect::Delete { branch } | Effect::Restack { branch, .. } | Effect::BringUp { branch } => {
                at(git, branch)
            }
            _ => String::new(),
        };
        said.say(format!("  {}{at}", e.will()));
    }
    for n in after.notes_typed() {
        said.say(n);
    }
    let them = if n == 1 { "it" } else { "them" };
    let question = format!("Merge {them}{}?", if plan.unbuilt_said().is_some() { " anyway" } else { "" });
    if !said.ask(args, &question)? {
        return Ok(true);
    }
    let merged = merge::run_as(git, s.forge.as_ref(), &plan, again)?;
    if let Some(moved) = merged.plan_again() {
        println!("Nothing was merged: {moved}. This is the plan now:");
        return Ok(false);
    }
    for line in merged.lines() {
        println!("{line}");
    }
    let mut synced = merge::sync_after(git, s.forge.as_ref(), &merged, &after.agreed)?;
    let left = std::mem::take(&mut synced.left);
    for line in synced.lines() {
        println!("{line}");
    }
    if !merged.is_partial() {
        let prs = plan.steps.iter().map(|s| s.pr).collect();
        println!("{}", Landed::all(prs, &*plan.trunk).says(None).title);
    }
    left.iter().for_each(|left| println!("{}", left.typed()));
    for ask in &synced.asks {
        println!("{}; `{CLI} sync` asks about it", ask.waits());
    }
    if let Some((id, _)) = merged.asked().and_then(|asked| asked.prs.last()) {
        println!("Once the host shows it merged, `{CLI} sync` brings this checkout up to date.");
        let keep = if plan.keep { " --keep-branches" } else { "" };
        println!(
            "If it never got the request, `{CLI} merge {id}{keep} --ask-again` looks first, then asks once more."
        );
    }
    if merged.is_partial() || synced.is_partial() {
        bail!("not everything landed; see above");
    }
    Ok(true)
}

use murdock_core::text::plural;

fn commits_asked(args: &Args) -> Option<Commits> {
    match (args.on("--one-commit"), args.on("--every-commit")) {
        (true, _) => Some(Commits::One),
        (_, true) => Some(Commits::Every),
        _ => None,
    }
}

fn merge_setup(args: &Args) -> Result<()> {
    use murdock_core::stack::setup;
    let (s, git) = git()?;
    let cfg = Config::load()?;
    let mut prefs = cfg.picked(&s.repo).and_then(|p| p.stack_merge.clone()).unwrap_or_default();
    let write = args.word(1) == Some("edit");
    let commits = commits_asked(args);
    if args.on("--on") || args.on("--off") {
        prefs.on = args.on("--on");
    }
    for id in args.vals("--checked") {
        if !prefs.checked.iter().any(|had| had == id) {
            prefs.checked.push(id.to_string());
        }
    }
    s.forge.warm();
    let caps = s.forge.capabilities();
    let history = setup::history(&git, s.forge.as_ref())
        .inspect_err(|e| eprintln!("could not read the merge history: {e:#}"))
        .ok();
    if let Some(c) = commits {
        prefs.commits = c;
    } else if cfg.picked(&s.repo).and_then(|p| p.stack_merge.as_ref()).is_none() {
        prefs.commits = setup::default_commits(&caps, history.as_ref());
    }
    let links = s.forge.settings_links();
    println!("{} · stack merges {}", s.repo.full_name(), if prefs.on { "on" } else { "off" });
    for n in setup::needs(&caps, history.as_ref(), &prefs.checked, prefs.commits) {
        let mark = if n.known.ok() {
            "✓"
        } else if n.known.refused() {
            "✗"
        } else {
            "?"
        };
        println!("{mark} {} — {} [{}]", n.title, n.says, n.known.source());
        if !n.known.ok()
            && let Some((_, url)) = n.link(&links)
        {
            println!("    check: {url}   then: {} merge setup edit --checked {}", cli!(), n.id);
        }
    }
    let lands = match prefs.commits {
        Commits::One => "one commit, squashed by the host, bottom first",
        Commits::Every => "every commit as written, fast-forwarded",
    };
    if caps.merges_stacks {
        println!("the host merges the group in one request. Check the merge method in the plan.");
    } else {
        println!("each pull request lands as {lands}");
    }
    let bases = cfg.picked(&s.repo).map(|p| p.bases.clone()).unwrap_or_default();
    println!(
        "Bases: {}{}",
        git.trunk().unwrap_or_default(),
        bases.iter().map(|b| format!(", {b}")).collect::<String>()
    );
    if write {
        Config::write_stack_merge(&s.repo, &prefs)?;
        super::tell_app("config", Some(git.root()));
        println!("saved");
    } else if !prefs.on {
        println!("turn on with `{} merge setup edit --on` (an agent asks the user first)", cli!());
    }
    Ok(())
}

/// Each pass is written down on its own, and nobody waits for the repository while a person is asked.
pub(super) fn sync_cmd(args: &Args) -> Result<()> {
    let mut yes = safe::Yeses::given(args);
    if args.on("--dry-run") {
        return safe::moving(true, rehearse_sync);
    }
    let pass = |agreed: &[Deed]| {
        let made = std::cell::RefCell::new(None);
        safe::moving(false, |rec| {
            let (s, git) = moving(rec)?;
            let report = sync_agreed(git, s.forge.as_ref(), agreed)?;
            report.lines().iter().for_each(|line| println!("{line}"));
            made.replace(Some(report));
            Ok(())
        })?;
        made.into_inner().context("the sync said nothing of how it went")
    };
    let mut report = pass(&[])?;
    if report.is_nothing() && report.asks.is_empty() {
        println!("nothing to do");
    }
    let mut asked: Vec<Deed> = Vec::new();
    loop {
        let mut agreed = Vec::new();
        for deed in &report.asks {
            if !asked.contains(deed) {
                asked.push(deed.clone());
                agreed.extend(yes.to(deed)?.then(|| deed.clone()));
            }
        }
        if agreed.is_empty() {
            break;
        }
        report = pass(&agreed)?;
    }
    for deed in &report.asks {
        match yes.asks {
            true => println!("left as it is: {}", deed.waits()),
            false => println!("{}\n  {CLI} sync --yes={}", deed.offer(), safe::code_for(deed)),
        }
    }
    if report.is_partial() {
        bail!("sync stopped; run it again once the reason above is dealt with");
    }
    let none = yes.codes.join(", ");
    match (none.as_str(), report.asks.as_slice()) {
        ("", _) => Ok(()),
        (_, []) => {
            println!("{none}: nothing waits for that yes any more");
            Ok(())
        }
        _ => bail!("{none} is not the code of anything above: what it was for is done, or has changed"),
    }
}

fn rehearse_sync(rec: Option<&Recording>) -> Result<()> {
    let (s, git) = moving(rec)?;
    let would = murdock_core::stack::rehearse::rehearse_sync(git, s.forge.as_ref())?;
    let (trunk, gained) = (&would.trunk, would.trunk_gains);
    if gained > 0 {
        println!("{trunk}: {gained} commit{} from origin", plural(gained));
    } else if would.report.is_nothing() && would.report.asks.is_empty() && would.pushed.is_empty() {
        println!("nothing to do");
    }
    would.report.lines().iter().for_each(|line| println!("{line}"));
    would.pushed.iter().for_each(|p| println!("{}", safe::describe_push(p)));
    would.report.asks.iter().for_each(|ask| println!("with a yes: {}", ask.says()));
    println!("dry run on a copy: nothing here, on origin or on the host was changed");
    Ok(())
}

fn push_over_cmd(rec: Option<&Recording>, args: &Args, shown: bool) -> Result<()> {
    use murdock_core::stack::{RewritesShared, only_behind, push_over_seen};
    let branch = args.val("--over").context("--over names no branch")?.to_string();
    let mut rewrite: Vec<String> = args.vals("--rewrite").map(String::from).collect();
    let git = kept(rec)?;
    if !git.branch_exists(&branch) {
        bail!("no local branch {branch}");
    }
    reused::hear(git, &branch)?;
    let remote = git.remote_tip("origin", &branch).with_context(|| format!("origin has no {branch}"))?;
    if let Some(why) = only_behind(git, &branch, &remote) {
        bail!(why);
    }
    let s = connect()?;
    let forge = Some(s.forge.as_ref());
    let here = git.rev_parse(&branch)?;
    let lost = git.commits(&branch, &remote)?;
    let mut said = safe::Plan::new();
    if lost.is_empty() {
        said.say(format!("{branch} already holds everything origin has; nothing would be replaced"));
    } else {
        said.say(format!("origin/{branch} loses {} commit{}:", lost.len(), plural(lost.len())));
        for c in &lost {
            said.say(format!("  {}  {}  {}", c.short(), c.author, c.message.subject));
        }
        said.say(format!("to keep them, run `{CLI} pull {branch}` instead"));
    }
    if let Some(another) = reused::known(git, &branch)? {
        said.say(another.says());
    }
    let back = plan::back_by(git, forge, &branch)?;
    back.iter().for_each(|b| said.say(b.to_string()));
    said.say(format!("origin/{branch} goes from {} to yours{}", twelve(&remote), at(git, &branch)));
    let asks = !lost.is_empty() && !rewrite.contains(&branch);
    let question = format!("Replace them with your {branch}?");
    let agreed = match back.is_empty() {
        false => said.ask_by_code(args, &question)?,
        true if shown || asks || safe::must_ask() || args.on("--dry-run") => said.ask(args, &question)?,
        true => true,
    };
    if !agreed {
        return Ok(());
    }
    let push = |rewrite: &[String]| {
        push_over_seen(git, forge, &branch, &remote, &Yes { rewrite, puts_back: &back, commit: Some(&here) })
    };
    let said = match push(&rewrite) {
        Err(e) => {
            let Some(r) = e.downcast_ref::<RewritesShared>().cloned() else { return Err(e) };
            if !confirm_rewrite(&r)? {
                bail!("{e}");
            }
            rewrite.push(r.branch);
            push(&rewrite)?
        }
        Ok(said) => said,
    };
    println!("{said}");
    Ok(())
}

pub(super) fn submit(rec: Option<&Recording>, args: &Args) -> Result<()> {
    safe::a_code_with_yes(args)?;
    let run = if args.on("--over") { push_over_cmd } else { push_cmd };
    match run(rec, args, false) {
        // What it puts back was not shown, or somebody took that off since.
        Err(e) if e.is::<PutsBack>() => run(rec, args, true),
        out => out,
    }
}

/// Whether the person agreed to drafts when they set their agents up. `args` is `--draft` and nothing else, so nothing
/// an agent can type widens it.
fn drafts_were_agreed(git: &Git, args: &Args) -> bool {
    args.is_only("--draft")
        && !safe::must_ask()
        && Here::read(git).is_ok_and(|here| here.answers().drafts_unasked())
}

/// The branches here that `named` are: each a branch, or a pull request by its number.
fn to_push(s: &Session, git: &Git, named: &[&str]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for word in named {
        let number = pull_request_number(word.strip_prefix('#').unwrap_or(word));
        if let Some(id) = number.filter(|_| git.branch_exists(word)) {
            bail!(
                "{word} is a branch here and a number: `#{id}` is the pull request, and the branch goes once it is checked out\nnothing was pushed"
            );
        }
        let branch = match number {
            Some(id) => {
                let pr = s.forge.get_pr(id)?;
                let branch = pr.branch_here()?.to_string();
                if !git.branch_exists(&branch) {
                    bail!("#{id} is from {branch}, and no branch here is called that\nnothing was pushed");
                }
                branch
            }
            None if git.branch_exists(word) => word.to_string(),
            None => bail!("no branch here is called {word}: `{CLI} branches` lists them\nnothing was pushed"),
        };
        if !out.contains(&branch) {
            out.push(branch);
        }
    }
    Ok(out)
}

fn push_cmd(rec: Option<&Recording>, args: &Args, shown: bool) -> Result<()> {
    let (s, git) = moving(rec)?;
    let forge = s.forge.as_ref();
    let draft = args.on("--draft");
    let dry = args.on("--dry-run");
    let all = args.on("--all");
    let mut store = Store::load(git)?;
    let tops = match args.words().as_slice() {
        _ if all => Vec::new(),
        [] => vec![git.current_branch()?],
        named => to_push(&s, git, named)?,
    };
    let followed = placed::hear_for_pushes(git, forge, &mut store, &tops)?;
    // The one branch it is of, where it is of one.
    let one = <&[String; 1]>::try_from(tops.as_slice()).ok().map(|[b]| b.as_str());
    let placed = one.and_then(|b| store.get(b));
    let onto = args.val("--onto");
    // Its own parent typed is the same push.
    let onto = onto.filter(|onto| placed.is_none_or(|t| t.parent != *onto));
    // Commits for somebody else's pull request.
    let theirs = match one {
        Some(b) if onto.is_none() => {
            pr_of(git, forge, b)?.is_some_and(|pr| pr.state == PrState::Open && !pr.author_is_me)
        }
        _ => false,
    };
    let whole = onto.is_none() && placed.is_some() && !theirs;
    let candidates: Vec<(String, String)> = match one {
        None if all => {
            // With no host to ask, origin takes each of them again.
            let own = LocalForge::default();
            let asked = if forge.is_away() { &own } else { forge };
            let local = local_prs(git, asked, &store)?;
            local.into_iter().filter_map(|l| l.parent.map(|p| (l.branch, p))).collect()
        }
        None => push_chains(git, forge, &store, &tops)?,
        Some(branch) if whole => push_chain(forge, &store, branch)?,
        Some(branch) => {
            let destination = match onto {
                Some(d) => d.to_string(),
                None => match store.get(branch) {
                    Some(t) => t.parent.clone(),
                    None => untracked_onto(git, forge, branch)?,
                },
            };
            vec![(branch.to_string(), destination)]
        }
    };
    let going: Vec<String> = candidates.iter().map(|(b, _)| b.clone()).collect();
    let (opening, points) = opening(git, forge, candidates.clone());
    let shows = shown || dry || safe::must_ask() || all || theirs || points || !opening.is_empty();
    // Whom it asks and what it links is worked out in the plan and nowhere else.
    let links = onto.is_none() && forge.capabilities().merges_stacks;
    let agreed_before = whole && !shown && drafts_were_agreed(git, args);
    let planned = match one {
        _ if !(shows || links || agreed_before) => Plan::default(),
        None if all => plan::push_all(git, forge)?,
        None => plan::push_named(git, forge, &tops)?,
        Some(branch) if whole => plan::push_stack(git, forge, branch)?,
        Some(branch) => {
            let parent = onto.or_else(|| opening.first().map(|(_, d)| d.as_str()));
            plan::push(git, forge, branch, parent)?
        }
    };
    let puts_back = !planned.asks.puts_back.is_empty();
    let beyond = match agreed_before {
        true => plan::beyond_a_draft(git, forge, &planned)?,
        false => None,
    };
    let shows = shows || puts_back || beyond.is_some();
    let mut planned = Plan { notes: planned.says(draft), ..planned };
    if shows {
        let mut said = safe::Plan::new();
        for (branch, destination) in &opening {
            let (msg, _) = pr_text(git, &store, branch, Some(destination))?;
            let twice = plan::title::opens_as(branch, &msg.subject);
            planned.notes.retain(|note| *note != twice);
            said.say(format!("{branch}{} → {destination} would open as:", at(git, branch)));
            said.say(format!("  {}", msg.subject));
            if !msg.body.trim().is_empty() {
                said.say("");
                for line in forge.planned_text(&msg.body).lines() {
                    said.say(format!("  {line}"));
                }
            }
            said.say("");
        }
        if let Some(branch) = one {
            let parent = opening.first().map(|(_, d)| d.as_str());
            let under = if store.is_tracked(branch) { Some(branch) } else { parent };
            let mut up = under.map(|b| store.ancestors(b)).unwrap_or_default();
            if whole {
                up.retain(|b| going.contains(b));
            }
            up.extend(parent.filter(|p| !store.is_tracked(branch) && store.is_tracked(p)).map(Into::into));
            up.push(branch.to_string());
            say_plan(&mut said, &planned, git, &up)?;
        } else {
            say_plan(&mut said, &planned, git, &if all { store.topological() } else { going })?;
        }
        if draft && !opening.is_empty() {
            said.say(if opening.len() == 1 { "  opened as a draft" } else { "  opened as drafts" });
        }
        if !opening.is_empty() {
            said.say(format!(
                "to change the text: `{CLI} pr BRANCH title edit TEXT`, `{CLI} pr BRANCH description edit --file FILE`"
            ));
        }
        let question = match (opening.len(), one.is_none()) {
            (0, false) => "Push it?",
            (0, true) => "Push them?",
            (1, _) => "Push and open it?",
            _ => "Push and open them?",
        };
        if let Some(why) = &beyond {
            // Beside the plan, which is the same one without the setup.
            eprintln!("Your setup sends drafts without asking, but not this: {why}.");
        }
        // Whoever is there to be asked is.
        let unasked = agreed_before && beyond.is_none() && !safe::somebody_is_there();
        let agreed = match (unasked, puts_back) {
            (true, _) => {
                said.aside("Not asked: your setup sends a finished change up as a draft.");
                true
            }
            (_, true) => said.ask_by_code(args, "Push it with that?")?,
            (_, false) => said.ask(args, question)?,
        };
        if !agreed {
            return Ok(());
        }
    }
    let asks = &planned.asks;
    let mut first = Vec::new();
    if !shows {
        followed.iter().for_each(|f| println!("{f}"));
        first.extend(asks.links.iter().map(|link| format!("- {}", link.title())));
        first.extend(asks.stays.iter().map(|stays| format!("  {stays}")));
        if whole || one.is_none() {
            let along = plan::push_takes_along(git, forge, &store, &candidates)?;
            first.extend(along.iter().map(|note| format!("  {note}")));
        }
        let under = plan::push_rewrites_under(git, forge, &candidates)?;
        first.extend(under.iter().map(|note| format!("  {note}")));
    }
    let submitted = match one {
        None if all => submit_all_as(git, forge, draft, asks),
        None => submit_named(git, forge, &tops, draft, asks),
        Some(branch) if whole => submit_stack(git, forge, branch, draft, asks),
        Some(branch) => submit_onto(git, forge, (branch, onto), draft, asks),
    };
    // One that has to ask after all says these in its plan.
    if !submitted.as_ref().is_err_and(|e| e.is::<PutsBack>()) {
        first.iter().for_each(|line| println!("{line}"));
    }
    let submitted = submitted?;
    if submitted.is_empty() && submitted.stopped.is_none() {
        println!("nothing to push");
    }
    for s in submitted.iter() {
        println!("{}", describe(s));
        if let Submitted::Created(o) = s {
            let names: Vec<&str> = o.pr.reviewers.iter().map(|r| r.name.as_str()).collect();
            if !names.is_empty() && !o.pr.draft {
                println!("  asked {} to review it", murdock_core::text::and(&names));
            } else if let Some(note) = asks
                .get(&o.pr.source_branch)
                .filter(|a| o.pr.draft || a.people.is_empty())
                .and_then(|a| a.note(&o.pr.source_branch, o.pr.draft))
            {
                println!("  {note}");
            }
        }
        for says in s.unasked() {
            println!("  {says}");
        }
    }
    if let Some(stopped) = &submitted.stopped {
        bail!("{}", stopped.describe());
    }
    Ok(())
}

pub(super) fn local_cmd(args: &Args) -> Result<()> {
    let (s, git) = git()?;
    let store = Store::load(&git)?;
    let local = said(git_alone(s.forge.as_ref(), |f| local_prs(&git, f, &store))?);
    if args.on("--json") {
        let rows: Vec<_> = local
            .iter()
            .map(|l| {
                serde_json::json!({ "branch": l.branch, "parent": l.parent, "title": l.title,
                    "commits": l.commits, "needs_restack": l.needs_restack, "head": l.head,
                    "link": s.place.url(&Which::Branch(l.branch.clone())) })
            })
            .collect();
        return print_json(&rows);
    }
    if local.is_empty() {
        println!("no local PRs; `{CLI} track [PARENT]` on a branch makes one");
        return Ok(());
    }
    for (depth, l) in stack_order(&local) {
        println!(
            "{}◌ {:<50} {} → {}  {} commit{}{}",
            "  ".repeat(depth),
            murdock_core::text::truncate(&l.title, 50),
            l.branch,
            l.parent.as_deref().unwrap_or("?"),
            l.commits,
            if l.commits == 1 { "" } else { "s" },
            if l.needs_restack { "  (needs restack)" } else { "" }
        );
    }
    match s.forge.kind() {
        ProviderKind::Local => println!("`{CLI} push --all` sends them to origin, parents first"),
        _ => println!("`{CLI} push --all` opens them on the host, parents first"),
    }
    Ok(())
}

/// `decline PR [--alone] [--delete-branches] [--yes]`, `decline PR --stack [--theirs] …`: the pull request is shown
/// first, since Bitbucket never opens one again, with where what stands on it goes.
pub(super) fn decline(rec: Option<&Recording>, args: &Args) -> Result<()> {
    let asked = pr_number(args.need(0)?)?;
    let picks = Picks {
        whole: args.on("--stack"),
        theirs: args.on("--theirs"),
        moves: !args.on("--alone") && !args.on("--stack"),
        deletes: args.on("--delete-branches"),
    };
    let why = match (args.val("--reason"), args.val("--reason-file")) {
        (Some(_), Some(_)) => {
            return Err(safe::Misuse(
                "give `--reason` or `--reason-file`, not both\nnothing was changed".into(),
            )
            .into());
        }
        (Some(text), None) => super::typed::some_text(text.to_string())?,
        (None, Some(file)) => super::typed::text_in(file)?,
        (None, None) => String::new(),
    };
    let s = connect()?;
    let forge = s.forge.as_ref();
    let bases = s.bases.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let git = rec.map(|git| &**git);
    let id = if picks.whole { decline::goes_on(git, forge, asked, &bases)? } else { asked };
    let plan = decline::plan(git, forge, id, &bases)?.because(&why);
    let pr = forge.get_pr(id)?;
    if let Some(behind) = plan.behind(picks) {
        let (on, under) = (&behind.on, &behind.branch);
        let then = match behind.first {
            First::Restack => format!("`{CLI} restack {on}`, then push {on}"),
            First::Push => format!("push {on}"),
            First::CheckOut => format!("`git checkout {on}`, `{CLI} restack {on}`, then push {on}"),
            First::Fetch => format!("`git fetch`, `{CLI} restack {on}`, then push {on}"),
            First::Unread => "try again once origin answers".to_string(),
            First::Pull => format!("`{CLI} pull {under}`, then `{CLI} restack {on}`, then push {on}"),
        };
        bail!(
            "{} Nothing was changed.\nTo bring it up to date: {then}. `{CLI} decline {id} --alone` leaves it where it is",
            behind.says
        );
    }
    let mut said = safe::Plan::new();
    if id != asked {
        said.say(format!("#{asked} is declined already. This goes on with what is open of its stack."));
    }
    said.say(format!("#{id} {}", pr.title));
    let at = pr.source_commit.as_deref().map(|c| format!(" at {}", twelve(c))).unwrap_or_default();
    said.say(format!("{}{at} → {}, by {}", pr.source_branch, pr.destination_branch, pr.author));
    said.say(plan.after(s.forge.kind(), picks));
    if picks.whole {
        said.say("From the top of the stack down:");
        for one in plan.declines(picks) {
            let at = one.head().map(|c| format!(" ({} at {})", one.branch, twelve(c))).unwrap_or_default();
            said.say(format!("- Decline {} {}{at}", one.named(), one.title));
        }
        plan.stays(picks).into_iter().chain(plan.warns(picks)).for_each(|line| said.say(line));
        if let Some(theirs) = plan.theirs().filter(|_| !picks.theirs) {
            said.aside(format!("{theirs}: `--theirs`"));
        }
    } else {
        plan.says(picks).iter().for_each(|line| said.say(line));
        if picks.moves && plan.asks() {
            said.aside("`--alone` declines it and moves nothing else");
        }
    }
    let off = plan.off_origin(picks);
    for (branch, at) in &off {
        said.say(format!("{} at {}", plan::title::delete_on_origin(branch), twelve(at)));
    }
    if picks.deletes {
        plan.stays_on_origin(picks).iter().for_each(|line| said.say(line));
        if off.is_empty() {
            said.say("No branch is deleted on origin.");
        }
    }
    if !why.is_empty() {
        said.say(format!("Why: {why}"));
    }
    let question = match picks.whole {
        true => format!("Decline the stack of #{id}?"),
        false => format!("Decline #{id}?"),
    };
    let agreed = match plan.needs_a_yes(picks) {
        true => said.ask_by_code(args, &question)?,
        false => said.ask(args, &question)?,
    };
    if !agreed {
        return Ok(());
    }
    let report = decline::run(rec, forge, &plan, picks, &bases)?;
    report.lines().iter().for_each(|line| println!("{line}"));
    if report.is_partial() {
        bail!("not all of it was declined; see above");
    }
    Ok(())
}

pub(super) fn status(args: &Args) -> Result<()> {
    let json = args.on("--json");
    let (s, git) = git()?;
    let current = git.branch_here()?;
    if !json {
        say_unfinished(&git);
    }
    if current == git.trunk()? {
        let ahead = trunk_ahead(&said(s.branch_status()?));
        if json {
            return print_json(&serde_json::json!({ "branch": current, "trunk": true,
                "state": ahead.map(|i| i.says()) }));
        }
        match ahead {
            Some(i) => println!("on {current} (trunk) · {}", i.says()),
            None => println!("on {current} (trunk)"),
        }
        if !git.has_origin()? {
            println!("{NO_ORIGIN}");
        }
        return Ok(());
    }
    let store = Store::load(&git)?;
    let infos = said(git_alone(s.forge.as_ref(), |f| branch_states(&git, f, &store, &live(&git)))?);
    let no_origin = !json && infos.iter().any(|i| i.facts.no_origin);
    match infos.iter().find(|i| i.current) {
        Some(i) if json => print_json(&state_json(&s, i))?,
        Some(i) => {
            println!("{}", describe_state(i, s.sync_how()));
            if let Some(gone) = &i.facts.parent_gone {
                println!("{}", gone.says(&i.branch));
            }
            if let Some(another) = i.another() {
                println!("{}. {}", another.says(), another.ways());
            }
        }
        None if json => print_json(&serde_json::json!({ "branch": current, "trunk": false, "state": null }))?,
        None => println!("{}", describe_branch(&s.branch_status()?.0)),
    }
    if no_origin {
        println!("{NO_ORIGIN}");
    }
    if !json {
        submodules(&git).iter().for_each(|line| println!("{line}"));
    }
    Ok(())
}

pub(super) fn branches(args: &Args) -> Result<()> {
    let (s, git) = git()?;
    let store = Store::load(&git)?;
    let mut all = said(git_alone(s.forge.as_ref(), |f| branch_states(&git, f, &store, &live(&git)))?);
    all.extend(trunk_ahead(&s.branch_status()?.0));
    if args.on("--json") {
        return print_json(&all.iter().map(|i| state_json(&s, i)).collect::<Vec<_>>());
    }
    say_unfinished(&git);
    for i in &all {
        println!("{}{}", if i.current { "* " } else { "  " }, describe_state(i, s.sync_how()));
    }
    if !git.has_origin()? {
        println!("{NO_ORIGIN}");
    }
    Ok(())
}

fn say_unfinished(git: &Git) {
    if let Some(begun) = git.unfinished() {
        println!("{}", begun.says());
    }
}

fn state_json(s: &Session, i: &BranchInfo) -> serde_json::Value {
    let is_trunk = s.git().and_then(|git| git.trunk()).is_ok_and(|trunk| trunk == i.branch);
    let branch = || (!is_trunk).then(|| Which::Branch(i.branch.clone()));
    let which = i.pr.as_ref().map(|p| Which::Number(p.id)).or_else(branch);
    serde_json::json!({
        "branch": i.branch,
        "parent": i.parent,
        "title": i.title,
        "state": i.says(),
        "next": i.next_step(s.sync_how()),
        "pr": i.pr.as_ref().map(|p| p.id),
        "url": i.pr.as_ref().and_then(|p| p.url.clone()),
        "link": which.map(|which| s.place.url(&which)),
        "behind": i.behind,
        "current": i.current,
    })
}

/// What was read. Where it is not the host's answer of now, stderr says how old it is and why; the read is done
/// all the same, so the exit code is 0.
pub(super) fn said<T>((value, down): (T, Down)) -> T {
    if let Some(down) = down {
        let shown = match down.read_at {
            Some(at) => format!("read {}", crate::when::ago_secs(at)),
            None => "read from git alone, so what has a pull request is not known".to_string(),
        };
        let why = if down.kind.is_credentials() { "refused the token" } else { "did not answer" };
        eprintln!("{shown}. The host {why}: {}", down.said);
    }
    value
}

pub fn describe_state(i: &BranchInfo, how: SyncHow) -> String {
    let id = i.pr.as_ref().map(|p| format!(" #{}", p.id)).unwrap_or_default();
    let behind = match i.parent.as_ref().filter(|_| i.behind) {
        Some(parent) => format!(" · behind {parent}"),
        None => String::new(),
    };
    let next = i.next_step(how).map(|label| format!("  → {label}")).unwrap_or_default();
    let onto = i.parent.as_ref().map(|p| format!(" → {p}")).unwrap_or_default();
    format!("{}{id}{onto}  {}{behind}{next}", i.branch, i.says())
}

/// The words of the window and the phone, then what an agent reads here: the title, the branches and the link.
fn describe(submitted: &Submitted) -> String {
    let says = submitted.says();
    let Some(pr) = submitted.pr() else { return says };
    let url = pr.url.as_deref().unwrap_or("");
    format!("{says}: {}  {} → {}  {url}", pr.title, pr.source_branch, pr.destination_branch)
}

pub fn describe_branch(st: &BranchStatus) -> String {
    if st.is_trunk() {
        return format!("on {} (trunk)", st.trunk);
    }
    match &st.pr {
        None => format!("{}: no PR yet", st.branch),
        Some(pr) => format!("{}: #{} {:?} → {}", st.branch, pr.id, pr.state, pr.destination_branch),
    }
}
