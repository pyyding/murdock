//! What a branch sat on is neither here nor on origin: somebody deleted it outside the app. Nothing is moved for
//! that by itself. A read shows the branch from where it was cut, and says where it can go.

use anyhow::{Result, bail};

use super::{Store, swallowed};
use crate::brand::CLI;
use crate::forge::{Forge, PrState, PullRequest};
use crate::git::Git;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentGone {
    pub parent: String,
    /// The commit the branch was cut at: what is above it is its own.
    pub base: String,
    /// Where the branch goes from here: where the parent landed, or the nearest that is left of what was under it.
    pub onto: String,
    /// All that the branch was built on is in `onto`, so it goes there with its own commits alone.
    pub landed: bool,
}

impl ParentGone {
    /// What is gone, and the commands that solve it.
    pub fn says(&self, branch: &str) -> String {
        let Self { parent, onto, .. } = self;
        format!(
            "{branch} sat on {parent}, which is gone. With {branch} checked out, `{CLI} track {onto}` puts it on \
             {onto}; `{CLI} untrack {branch}` removes its local pull request and keeps the branch"
        )
    }
}

/// Whether there is a branch `name` to sit on, here or on origin. A stack merge puts one on the commit it lands on.
pub(crate) fn there(git: &Git, name: &str) -> bool {
    let is_id = || matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit());
    git.branch_exists(name) || git.remote_tip("origin", name).is_some() || is_id() && git.has_commit(name)
}

/// The commit `branch` was cut at, by its record, or where it left trunk if that is not in it any more.
pub(crate) fn cut_at(git: &Git, store: &Store, branch: &str) -> Result<String> {
    match store.get(branch) {
        Some(t) if git.has_commit(&t.base) && git.is_ancestor(&t.base, branch) => Ok(t.base.clone()),
        _ => git.merge_base(&git.newest(&git.trunk()?), branch),
    }
}

/// What `parent_gone` will most likely ask the host about for `branches`: each branch under them, by the records, that is
/// not `there`. One that is a commit is on no host.
pub(super) fn names<'a>(store: &'a Store, branches: &[String], there: impl Fn(&str) -> bool) -> Vec<&'a str> {
    let mut gone = Vec::new();
    for b in branches {
        let mut at = store.get(b);
        while let Some(parent) = at.map(|t| t.parent.as_str()) {
            if there(parent) || crate::git::is_full_id(parent) || gone.contains(&parent) {
                break;
            }
            gone.push(parent);
            at = store.get(parent);
        }
    }
    gone
}

/// One gone branch, and what is known of where it went.
struct Link {
    name: String,
    /// What the branch above it had of it.
    has: String,
    /// The host's merge of all of that.
    merged: Option<String>,
}

/// What is known of `branch` where its parent is gone, else none. The host is asked only then. Where it does not
/// answer, what git shows is all that counts.
pub fn parent_gone(
    git: &Git,
    forge: Option<&dyn Forge>,
    store: &Store,
    branch: &str,
) -> Result<Option<ParentGone>> {
    let Some(t) = store.get(branch).filter(|t| !there(git, &t.parent)) else { return Ok(None) };
    let trunk = git.trunk()?;
    let base = cut_at(git, store, branch)?;
    let (mut at, mut has) = (t.parent.clone(), base.clone());
    let mut links: Vec<Link> = Vec::new();
    while !there(git, &at) && at != branch && !links.iter().any(|l| l.name == at) {
        let pr = merge_of(git, forge, &at, &has);
        let under = store.get(&at);
        let to = pr
            .as_ref()
            .map(|p| p.lands_on().to_string())
            .or_else(|| under.map(|u| u.parent.clone()))
            .unwrap_or_else(|| trunk.clone());
        links.push(Link {
            name: std::mem::replace(&mut at, to),
            has: has.clone(),
            merged: pr.and_then(|p| p.merge_commit),
        });
        // What it has of the next one down is what that one had when this was cut.
        if let Some(under) = under.filter(|u| git.is_ancestor(&u.base, &has)) {
            has.clone_from(&under.base);
        }
    }
    let under_itself = |b: &str| b == branch || store.ancestors(b).iter().any(|a| a == branch);
    if !there(git, &at) || under_itself(&at) {
        at = trunk;
    }
    // Its open pull request says where it goes, if a person or the host pointed it elsewhere.
    let pr = forge.and_then(|f| f.prs_for_branches(&[branch]).ok()?.remove(branch));
    let goes = pr.filter(|p| p.state == PrState::Open && p.is_of(branch)).map(|p| p.destination_branch);
    if let Some(to) = goes.filter(|to| there(git, to) && !under_itself(to)) {
        at = to;
    }
    if let Some(other) = swallowed(git, store, branch, &at)?.filter(|b| !under_itself(b)) {
        at = other;
    }
    // From another cut nobody can tell what it had of them. One it had nothing of says nothing.
    let known: Vec<bool> = links.iter().filter_map(|link| is_in(git, store, link, &at)).collect();
    let landed = t.base == base && !known.is_empty() && known.iter().all(|&is| is);
    Ok(Some(ParentGone { parent: t.parent.clone(), base, onto: at, landed }))
}

/// The merged pull request of the gone branch `name`, where it had all of that up to `has`.
fn merge_of(git: &Git, forge: Option<&dyn Forge>, name: &str, has: &str) -> Option<PullRequest> {
    let pr = forge?.prs_for_branches(&[name]).ok()?.remove(name)?;
    let head = pr.source_commit.as_deref().filter(|h| !h.is_empty())?;
    let all = pr.state == PrState::Merged && !pr.from_fork && super::had_all(git, head, has);
    all.then_some(pr)
}

/// Whether what the branch had of `link` is in `onto`: by the host's merge of it, or by its changes. In doubt it is
/// not: it then goes along, and nothing is lost. None where it had nothing of it.
fn is_in(git: &Git, store: &Store, link: &Link, onto: &str) -> Option<bool> {
    let onto = git.newest(onto);
    if link.merged.as_deref().is_some_and(|at| git.has_commit(at) && git.is_ancestor(at, &onto)) {
        return Some(true);
    }
    let Some(t) = store.get(&link.name) else { return Some(false) };
    (t.base != link.has).then(|| {
        git.is_ancestor(&t.base, &link.has) && git.range_landed(&link.has, &onto, &t.base).unwrap_or(false)
    })
}

/// Whether nothing of `branch` goes along to its children when it is deleted: `onto` has it, or what it was built on.
pub(crate) fn needs_none(git: &Git, forge: Option<&dyn Forge>, gone: &ParentGone, branch: &str) -> bool {
    let merged = || merge_of(git, forge, branch, branch)?.merge_commit;
    let there = |at: String| git.has_commit(&at) && git.is_ancestor(&at, &git.newest(&gone.onto));
    gone.landed || merged().is_some_and(there)
}

/// Where what sat on a merged branch goes: `under`, what that one sat on, or where the host `merged` it if that is
/// gone.
pub(crate) fn past(git: &Git, under: String, merged: Option<&str>) -> String {
    match merged.filter(|to| !there(git, &under) && there(git, to)) {
        Some(to) => to.to_string(),
        None => under,
    }
}

/// The same, held to `onto`: what was shown is what is done.
pub(crate) fn on(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    branch: &str,
    onto: &str,
) -> Result<ParentGone> {
    match parent_gone(git, Some(forge), store, branch)? {
        Some(gone) if gone.onto == onto => Ok(gone),
        Some(gone) => bail!("{branch} would go on {} now, not on {onto}; look again", gone.onto),
        None => bail!("what {branch} sits on is there; look again"),
    }
}

/// The commits up to `at` that go along to where it goes, as they are nowhere else, by subject.
pub(crate) fn along(git: &Git, gone: &ParentGone, at: &str) -> Result<Vec<String>> {
    match gone.landed {
        true => Ok(Vec::new()),
        false => git.subjects(&git.newest(&gone.onto), at),
    }
}

/// Refuses what needs the parent of `branch`, in one sentence.
pub(crate) fn refuse(git: &Git, forge: Option<&dyn Forge>, store: &Store, branch: &str) -> Result<()> {
    match parent_gone(git, forge, store, branch)?.filter(|_| git.branch_exists(branch)) {
        Some(gone) => bail!("{}", gone.says(branch)),
        None => Ok(()),
    }
}

/// The same of a push, for each that would go to where it sat.
pub(crate) fn refuse_push(
    git: &Git,
    forge: &dyn Forge,
    store: &Store,
    chain: &[(String, String)],
) -> Result<()> {
    let sits = |(b, to): &&(String, String)| store.get(b).is_some_and(|t| t.parent == *to);
    chain.iter().filter(sits).try_for_each(|(b, _)| refuse(git, Some(forge), store, b))
}

/// One line for each branch here whose parent is gone, but for one that is somebody else's or is over.
pub(crate) fn lines(git: &Git, forge: &dyn Forge, store: &Store) -> Vec<String> {
    let left: Vec<String> = (store.topological().into_iter())
        .filter(|b| git.branch_exists(b) && store.get(b).is_some_and(|t| !there(git, &t.parent)))
        .collect();
    let names: Vec<&str> = left.iter().map(String::as_str).collect();
    let prs = if names.is_empty() {
        Default::default()
    } else {
        forge.prs_for_branches(&names).unwrap_or_default()
    };
    let mine = |b: &&String| prs.get(*b).is_none_or(|p| p.state != PrState::Merged && p.author_is_me);
    left.iter()
        .filter(mine)
        .filter_map(|b| Some(parent_gone(git, Some(forge), store, b).ok()??.says(b)))
        .collect()
}
