//! Whether the commit that merges was built, where one before it was. A pull request's own list can hold the pass of a
//! commit it had before, and that says nothing of the newest (`docs/stack-merge.md`, "No build yet").

use anyhow::{Context, Result};

use super::{Build, BuildState, Forge, ProviderKind, PullRequest, RanOn, build_summary};
use crate::git::{Git, same_commit};

/// How long after a push a build may take to begin. After that none is waited for by itself.
pub const BUILDS_START: std::time::Duration = std::time::Duration::from_secs(3 * 60);

/// The button that merges all the same, where a person may.
pub const ANYWAY: &str = "Merge anyway";

/// Why the newest commit has no build to go by, though an older one was built and nobody meant this one not to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unbuilt {
    /// It was pushed just now, so a build may still begin: nothing merges.
    Soon,
    /// None began in `BUILDS_START`: a person may merge it all the same.
    Quiet,
    /// The host's builds could not be read: likewise.
    Unread,
}

impl Unbuilt {
    pub fn says(self) -> &'static str {
        match self {
            Self::Soon => "No build yet for the newest commit",
            Self::Quiet => "No build yet for the newest commit, 3 minutes after the push",
            Self::Unread => "The builds of the newest commit could not be read",
        }
    }

    /// The same beside a pull request in a list, where its builds are said.
    pub fn short(self) -> &'static str {
        match self {
            Self::Soon | Self::Quiet => "no build yet",
            Self::Unread => "builds not read",
        }
    }

    /// Whether a person who reads why may merge it. Nothing else does.
    pub fn may_go(self) -> bool {
        self != Self::Soon
    }
}

/// What the builds say of the commit that merges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Newest {
    /// The builds are its own, or the pull request never had one.
    Own,
    /// It has none and was not meant to: it says so to the host's CI, or has the files of a commit that passed.
    Meant,
    Without(Unbuilt),
}

impl Newest {
    pub fn without(self) -> Option<Unbuilt> {
        match self {
            Self::Without(why) => Some(why),
            _ => None,
        }
    }
}

/// What a person was told of the builds of the commit they merge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Told {
    /// Nothing: they are looked at before the merge goes out.
    #[default]
    Nothing,
    /// There was nothing to tell. A commit that was built stays so.
    Fine,
    /// Why it has none to go by, and they merge it anyway.
    Anyway(Unbuilt),
}

impl Told {
    pub fn of(newest: Newest) -> Self {
        match newest.without() {
            None => Self::Fine,
            Some(why) if why.may_go() => Self::Anyway(why),
            Some(_) => Self::Nothing,
        }
    }
}

/// The builds to go by for `pr` at `tip`, the commit that merges: its own, or where it has none what the pull request
/// lists. One request more than that list, and where there are none a second on GitHub alone.
pub fn look(git: Option<&Git>, forge: &dyn Forge, pr: &PullRequest, tip: &str) -> (Vec<Build>, Newest) {
    read(git, forge, pr, tip).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::forge", "#{}: the builds of {tip} were not read: {e:#}", pr.id);
        (Vec::new(), Newest::Without(Unbuilt::Unread))
    })
}

fn read(git: Option<&Git>, forge: &dyn Forge, pr: &PullRequest, tip: &str) -> Result<(Vec<Build>, Newest)> {
    let whole = git.and_then(|git| git.commit_id(tip).ok());
    let tip = whole.as_deref().unwrap_or(tip);
    let listed = forge.builds(pr.id)?;
    if listed.is_empty() && !forge.built_before(pr.id, tip)? {
        return Ok((listed, Newest::Own));
    }
    let own = forge.commit_builds(pr.id, tip)?;
    if !own.is_empty() {
        return Ok((own, Newest::Own));
    }
    Ok((listed, without_own(git, forge, pr, tip)))
}

/// Of `tip`, which has no build while one before it did.
fn without_own(git: Option<&Git>, forge: &dyn Forge, pr: &PullRequest, tip: &str) -> Newest {
    if git.is_some_and(|git| meant(git, forge, pr, tip)) {
        return Newest::Meant;
    }
    let since = pushed_at(git, pr, tip).unwrap_or_else(|| first_seen(git, forge, pr, tip));
    let waited = crate::now().saturating_sub(since);
    let why = if waited < BUILDS_START.as_secs() { Unbuilt::Soon } else { Unbuilt::Quiet };
    Newest::Without(why)
}

/// What the page of `pr` shows, where the host has it at `tip` and lists the builds `listed`: those of `tip` alone, and
/// why it has none where the merge card would say so. Mostly the list says whose they are, and nothing is asked;
/// `built_before` is asked where there are none.
pub fn on_page(
    git: Option<&Git>,
    forge: &dyn Forge,
    pr: &PullRequest,
    tip: &str,
    listed: Result<Vec<Build>>,
    built_before: impl FnOnce() -> Result<bool>,
) -> Result<(Vec<Build>, Option<Unbuilt>)> {
    let listed = listed?;
    if listed.is_empty() {
        // The host has none of `tip`: one that lists those of other commits says never built.
        let before = built_before()?;
        let newest = if before { without_own(git, forge, pr, tip) } else { Newest::Own };
        return Ok((listed, newest.without()));
    }
    let mut own = Vec::new();
    let mut unsure = false;
    for build in listed {
        let its = match &build.ran_on {
            Some(RanOn::Commit(on)) => same(on, tip),
            Some(RanOn::Merge(on)) => forge.is_merge_of(on, tip)?,
            None => {
                unsure = true;
                false
            }
        };
        own.extend(its.then_some(build));
    }
    if own.is_empty() || unsure {
        own = forge.commit_builds(pr.id, tip)?;
    }
    let newest = if own.is_empty() { without_own(git, forge, pr, tip) } else { Newest::Own };
    Ok((own, newest.without()))
}

/// What is said over a merge that a person may do while builds of its newest commit run.
pub fn still_running(listed: &[Build], head: Option<&str>) -> Option<String> {
    let running = not_older(listed, head).iter().filter(|b| b.state == BuildState::Running).count();
    match running {
        0 => None,
        1 => Some("1 build is still running".into()),
        n => Some(format!("{n} builds are still running")),
    }
}

/// Of `listed`, those not known to be of another commit than `head`. Asks nothing.
pub fn not_older(listed: &[Build], head: Option<&str>) -> Vec<Build> {
    let fits = |b: &&Build| match (&b.ran_on, head) {
        (Some(RanOn::Commit(on)), Some(head)) => same(on, head),
        _ => true,
    };
    listed.iter().filter(fits).cloned().collect()
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a == b || same_commit(a, b)
}

/// Whether what a person was `told` still lets `pr` merge at `tip`, else what is in the way.
pub fn holds(
    git: Option<&Git>,
    forge: &dyn Forge,
    pr: &PullRequest,
    tip: &str,
    told: Told,
) -> std::result::Result<(), String> {
    match told {
        Told::Fine => Ok(()),
        Told::Nothing => look(git, forge, pr, tip).1.without().map_or(Ok(()), |why| Err(why.says().into())),
        Told::Anyway(why) => began_since(forge, pr.id, tip, why).map_or(Ok(()), Err),
    }
}

/// What a person who reads `why` and merges `id` at `tip` anyway was not told: a build that began since, or that it
/// cannot be read whether one did.
pub(crate) fn began_since(forge: &dyn Forge, id: u64, tip: &str, why: Unbuilt) -> Option<String> {
    let read = || forge.commit_builds(id, tip);
    let own = match read().or_else(|_| read()) {
        Ok(own) => own,
        Err(_) if why == Unbuilt::Unread => return None,
        Err(e) => return Some(format!("#{id}: {}: {e:#}", Unbuilt::Unread.says())),
    };
    let (says, _) = build_summary(&own).filter(|(_, state)| *state != BuildState::Passed)?;
    Some(format!("A build of #{id}'s newest commit began meanwhile: {says}"))
}

fn meant(git: &Git, forge: &dyn Forge, pr: &PullRequest, tip: &str) -> bool {
    let says_so = git.message_of(tip).is_ok_and(|message| skips_ci(forge, &message));
    says_so || same_files(git, pr, tip).iter().any(|c| passed(forge, pr.id, c))
}

fn passed(forge: &dyn Forge, id: u64, commit: &str) -> bool {
    let builds = forge.commit_builds(id, commit).ok();
    builds.and_then(|b| build_summary(&b)).is_some_and(|(_, state)| state == BuildState::Passed)
}

/// Whether the host's own CI takes `message` to say that its commit is not to be built.
fn skips_ci(forge: &dyn Forge, message: &str) -> bool {
    let has = |words: &[&str], of: &str| words.iter().any(|w| of.contains(w));
    match forge.kind() {
        // Read in the first 200 characters only.
        ProviderKind::Bitbucket => {
            let start: String = message.chars().take(200).collect();
            forge.capabilities().skip_ci.is_some() && has(&["[skip ci]", "[ci skip]"], &start)
        }
        ProviderKind::GitHub => {
            has(&["[skip ci]", "[ci skip]", "[no ci]", "[skip actions]", "[actions skip]"], message)
        }
        ProviderKind::GitLab => has(&["[skip ci]", "[ci skip]"], &message.to_lowercase()),
        ProviderKind::Local => false,
    }
}

/// The commits of `pr` before `tip` that have its files, the newest three: where it stood on origin, and what is in it.
fn same_files(git: &Git, pr: &PullRequest, tip: &str) -> Vec<String> {
    let Ok(tree) = git.tree_of(tip) else { return Vec::new() };
    let stood = git.stood_there(&pr.source_branch).into_iter().rev().map(|s| s.at);
    let inside = git.commits_between(&crate::git::on_origin(&pr.destination_branch), tip);
    let mut all: Vec<String> = Vec::new();
    for commit in stood.chain(inside.unwrap_or_default()) {
        if commit != tip && !all.contains(&commit) && git.tree_of(&commit).is_ok_and(|t| t == tree) {
            all.push(commit);
        }
        if all.len() == 3 {
            break;
        }
    }
    all
}

/// When origin's copy of the branch here came to `tip`: by a push from here, or by a fetch, which is later.
fn pushed_at(git: Option<&Git>, pr: &PullRequest, tip: &str) -> Option<u64> {
    let (at, commit) = git.filter(|_| !pr.is_strangers())?.origin_came_to(&pr.source_branch)?;
    same_commit(&commit, tip).then_some(at)
}

/// When this was first asked of `tip`: from then its three minutes count where nothing says when it was pushed.
fn first_seen(git: Option<&Git>, forge: &dyn Forge, pr: &PullRequest, tip: &str) -> u64 {
    static SEEN: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());
    const KEPT: usize = 100;
    let now = crate::now();
    let note = |all: &mut Vec<(String, u64)>, key: String| match all.iter().find(|(k, _)| *k == key) {
        Some((_, at)) => (*at, false),
        None => {
            all.push((key, now));
            all.drain(..all.len().saturating_sub(KEPT));
            (now, true)
        }
    };
    // Held for the file too: a stack's are looked at side by side.
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(git) = git else {
        let key = format!("{} {} {tip}", forge.commit_url(tip).unwrap_or_default(), pr.id);
        return note(&mut seen, key).0;
    };
    let file = crate::brand::repo_dir(git.git_common_dir()).join("unbuilt-seen.json");
    let mut all: Vec<(String, u64)> = crate::disk::read_kept(&file);
    let (at, new) = note(&mut all, format!("{} {tip}", pr.id));
    if new {
        let write = || crate::disk::write_whole(&file, &serde_json::to_vec(&all).context("as JSON")?);
        if let Err(e) = write() {
            tracing::warn!(target: "murdock::forge", "when {tip} was first seen is not kept: {e:#}");
        }
    }
    at
}
