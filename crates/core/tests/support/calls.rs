//! What the app does with a plan before it, called without one: nobody is about, or the test is not of that.

use anyhow::Result;
use murdock_core::flow::Report;
use murdock_core::forge::Forge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::asked::Asks;
use murdock_core::stack::plan::Pin;
use murdock_core::stack::{self, Restacked, Store, Submitted, WentTo, Yes};

/// Where a branch and its stack stand, for what a plan of now would have shown.
pub fn pin_of(git: &Recording, branch: &str) -> Pin {
    Pin::of(git, branch, None).unwrap()
}

/// Where its pull request goes, the same way.
pub fn goes_now(forge: &dyn Forge, branch: &str) -> WentTo {
    WentTo::of(forge.pr_for_branch(branch).unwrap().as_ref())
}

/// Where origin has it, the same way.
pub fn origin_at(git: &Recording, branch: &str) -> String {
    git.remote_heads("origin", &[branch]).unwrap().remove(branch).unwrap_or_default()
}

pub fn push_branch(git: &Recording, branch: &str) -> Result<String> {
    stack::push_branch_with(git, None, branch, &Yes::default())
}

pub fn push_over(git: &Recording, branch: &str) -> Result<String> {
    push_over_rewriting(git, branch, &[])
}

pub fn push_over_rewriting(git: &Recording, branch: &str, rewrite: &[String]) -> Result<String> {
    stack::push_over_seen(git, None, branch, &origin_at(git, branch), &Yes { rewrite, ..Yes::default() })
}

pub fn submit_all(git: &Recording, forge: &dyn Forge, asks: &Asks) -> Result<Report<Submitted>> {
    stack::submit_all_as(git, forge, false, asks)
}

pub fn submit_current_branch(
    git: &Recording,
    forge: &dyn Forge,
    destination: Option<&str>,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    stack::submit_onto(git, forge, (&git.current_branch()?, destination), draft, asks)
}

/// Of one that is tracked.
pub fn submit_up_to(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    draft: bool,
    asks: &Asks,
) -> Result<Report<Submitted>> {
    let parent = Store::load(git)?.get(branch).expect("tracked").parent.clone();
    stack::submit_local(git, forge, branch, &parent, draft, asks)
}

pub fn restack(git: &Recording, from: &str) -> Result<Restacked> {
    Ok(stack::restack_seen(git, None, from, &pin_of(git, from))?.0)
}

pub fn update(git: &Recording, forge: &dyn Forge, branch: &str) -> Result<Report> {
    let seen = stack::plan::restack(git, forge, branch)?.pin;
    stack::update_seen(git, forge, branch, &seen.unwrap_or_else(|| pin_of(git, branch)))
}

/// Into the newest commit of the branch that is checked out.
pub fn amend_here(git: &Recording, patch: &str) -> Result<String> {
    stack::amend(git, &git.current_branch()?, patch)
}
