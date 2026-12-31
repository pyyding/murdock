//! What the app does with a plan before it, called without one: nobody is about, or the test is not of that.

use anyhow::Result;
use murdock_core::flow::Report;
use murdock_core::forge::Forge;
use murdock_core::git::journal::Recording;
use murdock_core::stack::asked::Asks;
use murdock_core::stack::plan::Pin;
use murdock_core::stack::{self, Restacked, Store, Submitted, Yes};

pub fn push_branch(git: &Recording, branch: &str) -> Result<String> {
    stack::push_branch_with(git, None, branch, &Yes::default())
}

pub fn push_over(git: &Recording, branch: &str) -> Result<String> {
    push_over_rewriting(git, branch, &[])
}

pub fn push_over_rewriting(git: &Recording, branch: &str, rewrite: &[String]) -> Result<String> {
    stack::push_over_seen(git, None, branch, None, &Yes { rewrite, ..Yes::default() })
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
    Ok(stack::restack_seen(git, None, from, &Pin::of(git, from, None)?)?.0)
}

pub fn update(git: &Recording, forge: &dyn Forge, branch: &str) -> Result<Report> {
    stack::update_seen(git, forge, branch, None)
}

/// Into the newest commit of the branch that is checked out.
pub fn amend_here(git: &Recording, patch: &str) -> Result<String> {
    stack::amend(git, &git.current_branch()?, patch)
}
