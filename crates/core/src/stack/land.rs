use anyhow::{Result, bail};

use super::bases::Keep;
use super::plan::{Plan, title};
use super::{Store, drop_branch, guard_worktree, refuse_while_it_waits};
use crate::flow::{Next, Report, Stopped};
use crate::forge::Forge;
use crate::git::journal::Recording;
use crate::git::{Git, Rebase};
use crate::progress;

struct Reading {
    trunk: String,
    onto: String,
    origin: bool,
    lands: Vec<String>,
    rebase: bool,
    stays: Option<String>,
}

fn read(git: &Git, forge: &dyn Forge, branch: &str, fetch: bool) -> Result<Reading> {
    let trunk = git.trunk()?;
    if branch == trunk {
        bail!("{branch} is trunk; push it instead");
    }
    if !git.branch_exists(branch) {
        bail!("no local branch {branch}");
    }
    refuse_while_it_waits(git, &Store::load(git)?, branch)?;
    let origin = git.has_origin()?;
    if origin && fetch {
        progress::run(title::fetch(&trunk), || git.fetch_branch("origin", &trunk))?;
    }
    let onto = match origin && git.remote_tip("origin", &trunk).is_some() {
        true => format!("origin/{trunk}"),
        false => trunk.clone(),
    };
    if onto != trunk {
        let mine = git.subjects(&onto, &trunk)?.len();
        if mine > 0 {
            bail!(
                "{trunk} has {mine} commit{} {onto} does not; push or drop {} first",
                crate::text::plural(mine),
                if mine == 1 { "it" } else { "them" }
            );
        }
    }
    let lands = git.subjects(&onto, branch)?;
    if lands.is_empty() {
        bail!("{branch} has nothing {onto} does not; delete it instead");
    }
    let rebase = !git.is_ancestor(&onto, branch);
    let stays = Keep::of(git, forge)?.why(branch, None).map(|why| why.says(branch));
    Ok(Reading { trunk, onto, origin, lands, rebase, stays })
}

pub fn plan(git: &Git, forge: &dyn Forge, branch: &str) -> Result<Plan> {
    Plan::or_blocked((|| {
        let r = read(git, forge, branch, false)?;
        let mut steps = Vec::new();
        if r.origin {
            steps.push(title::fetch(&r.trunk));
        }
        if r.rebase {
            steps.push(title::rebase(branch, &r.onto));
        }
        if r.origin {
            steps.push(title::push_plain(&r.trunk));
        } else {
            steps.push(title::fast_forward_to(&r.trunk, branch));
        }
        let tree = git.worktree_of(branch)?.filter(|_| r.stays.is_none());
        steps.extend(tree.as_deref().map(title::remove_worktree));
        if r.stays.is_none() {
            steps.push(title::delete_branch(branch));
        }
        let n = r.lands.len();
        let mut notes = vec![format!(
            "{n} commit{} on {}, no pull request: {}",
            crate::text::plural(n),
            r.trunk,
            r.lands.iter().rev().cloned().collect::<Vec<_>>().join(" · ")
        )];
        if r.rebase {
            notes.push(format!(
                "{} moved since {branch} was cut; a conflict stops it before anything is pushed",
                r.trunk
            ));
        }
        notes.extend(r.stays.clone());
        if let Some(path) = tree {
            notes.extend(super::plan::goes_with(&path)?);
        }
        notes.push(format!("A plain push: origin/{} is never written over", r.trunk));
        anyhow::Ok(Plan { steps, notes, ..Plan::default() })
    })())
}

pub fn land(git: &Recording, forge: &dyn Forge, branch: &str) -> Result<Report> {
    let r = read(git, forge, branch, true)?;
    let (mut done, mut left) = (Vec::new(), Vec::new());
    if r.rebase {
        let holder = git.holder_of(branch)?;
        let at = match &holder {
            Some(path) => Git::open(path)?,
            None => Git::clone(git),
        };
        guard_worktree(&at)?;
        let original = at.current_branch().ok();
        let base = at.merge_base(&r.onto, branch)?;
        let step = progress::step(title::rebase(branch, &r.onto));
        match at.rebase_onto(&r.onto, &base, branch)? {
            Rebase::Done => step.done(),
            Rebase::Conflict(detail) => {
                step.fail(format!("conflicts with {}; the rebase was aborted", r.onto));
                at.rebase_abort()?;
                if let Some(o) = original.filter(|o| at.branch_exists(o)) {
                    at.checkout(&o)?;
                }
                return Ok(Report::stopped(
                    done,
                    Stopped::at(
                        branch,
                        format!(
                            "{branch} conflicts with {}; restack it onto {} (`git rebase {}`), then land it again\n{detail}",
                            r.onto, r.trunk, r.onto
                        ),
                        Next::ByHand,
                    ),
                ));
            }
        }
        if let Some(o) = original.filter(|o| o != branch && at.branch_exists(o)) {
            at.checkout(&o)?;
        }
        let mut store = Store::load(git)?;
        if let Some(t) = store.branches.get_mut(branch) {
            t.base = git.rev_parse(&r.onto)?;
            store.save(git, &format!("land {branch}: rebased onto {}", r.onto))?;
        }
        done.push(format!("{branch} rebased onto {}", r.onto));
    }
    let tip = git.rev_parse(branch)?;
    let n = r.lands.len();
    if r.origin {
        progress::run(title::push_plain(&r.trunk), || {
            let sent = git.push_commit_to("origin", &tip, &r.trunk);
            sent.or_else(|e| super::exact::took(git, &r.trunk, &tip, e))
        })?;
        done.push(format!("Pushed {n} commit{} from {branch} to {}", crate::text::plural(n), r.trunk));
        let step = progress::step(title::fast_forward(&r.trunk));
        match git.fast_forward_branch("origin", &r.trunk) {
            Ok(()) => step.done(),
            Err(e) => {
                let stays = super::not_updated(&r.trunk, e, "sync");
                step.done_with(stays.says.clone());
                left.push(stays);
            }
        }
    } else {
        progress::run(title::fast_forward_to(&r.trunk, branch), || git.advance(&r.trunk, &tip))?;
        done.push(format!("Brought {n} commit{} from {branch} into {}", crate::text::plural(n), r.trunk));
    }
    if let Some(why) = r.stays {
        left.push(crate::flow::Left::of(branch, why));
        return Ok(Report { left, ..Report::ok(done) });
    }
    match drop_branch(git, None, (branch, &tip), Some(&r.trunk)) {
        Ok(line) => done.push(line),
        Err(e) => {
            let stop = Stopped::at(branch, format!("landed, but {branch} was kept: {e:#}"), Next::ByHand);
            return Ok(Report { left, ..Report::stopped(done, stop) });
        }
    }
    Ok(Report { left, ..Report::ok(done) })
}
