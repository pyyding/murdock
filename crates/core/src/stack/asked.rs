//! Who is asked to review a pull request the host has not seen. A plan works it out, and the push
//! asks whom its plan named and nobody else.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};

use super::links::Link;
use super::still::Part;
use super::{Back, Opened, Store, track};
use crate::config::{Config, RepoRef};
use crate::forge::{Forge, Member, PrState, ProviderKind, PullRequest, Unasked};
use crate::git::Git;
use crate::git::journal::Recording;

/// What the plan of a push told the person: whom each pull request that it opens asks, by its branch, what it puts
/// back on origin, what it links there, and what it leaves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asks {
    of: BTreeMap<String, ToAsk>,
    pub puts_back: Vec<Back>,
    pub links: Vec<Link>,
    pub stays: Vec<Stays>,
    /// The chain as the plan had it, bottom first. The push sends this or nothing. Empty: no plan was made.
    pub goes: Vec<Goes>,
}

/// A branch as a plan had it go: this commit over that tip, and what becomes of its pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goes {
    pub branch: String,
    pub onto: String,
    pub commit: String,
    pub over: Option<String>,
    pub pr: Does,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Does {
    Opens,
    /// It is open and goes there already.
    Stands(u64),
    /// It is open and is pointed there, from where it goes.
    Points {
        pr: u64,
        from: String,
    },
    /// No host has pull requests of it.
    Kept,
}

/// The branches of a stack that a push of everything leaves, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stays {
    pub branches: Vec<String>,
    pub why: String,
}

impl std::fmt::Display for Stays {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stay = if self.branches.len() == 1 { "stays" } else { "stay" };
        write!(f, "{} {stay}: {}", self.branches.join(", "), self.why)
    }
}

impl std::ops::Deref for Asks {
    type Target = BTreeMap<String, ToAsk>;

    fn deref(&self) -> &Self::Target {
        &self.of
    }
}

impl std::ops::DerefMut for Asks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.of
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    /// Somebody chose them for this one.
    Chosen,
    /// The host's own default reviewers.
    Host,
    /// `default_reviewers` of the repository, where the host has none or may not say.
    Setting,
    Nobody,
    /// The host did not answer, and nobody is set here either.
    Unread(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToAsk {
    pub people: Vec<Member>,
    pub by: By,
}

impl ToAsk {
    pub fn chosen(people: &[Member]) -> Self {
        Self { people: people.to_vec(), by: By::Chosen }
    }

    fn nobody(by: By) -> Self {
        Self { people: Vec::new(), by }
    }

    /// Nobody asks themselves.
    fn without_me(mut self, forge: &dyn Forge) -> Self {
        if !self.people.is_empty()
            && let Some(me) = forge.my_id()
        {
            self.people.retain(|m| m.id != me);
        }
        self
    }

    pub fn names(&self) -> String {
        names_of(&self.people)
    }

    /// Where they come from, or why there are none.
    pub fn why(&self, host: ProviderKind) -> String {
        match &self.by {
            By::Chosen if self.people.is_empty() => "chosen to ask nobody".into(),
            By::Chosen => "chosen for this one".into(),
            By::Host => format!("{}'s default reviewers", host.label()),
            By::Setting => "this repository's default reviewers, set here".into(),
            By::Nobody => "no default reviewers are set".into(),
            By::Unread(why) => format!("the default reviewers could not be read: {why}"),
        }
    }

    /// What the plan of a push says of it.
    pub fn note(&self, branch: &str, draft: bool) -> Option<String> {
        let once = if draft { " once it is marked ready" } else { "" };
        match &self.by {
            _ if !self.people.is_empty() => {
                Some(format!("{branch} asks {} to review it{once}", self.names()))
            }
            By::Unread(why) => Some(format!(
                "{branch} asks nobody to review it: the default reviewers could not be read: {why}"
            )),
            _ => None,
        }
    }
}

pub fn names_of(people: &[Member]) -> String {
    crate::text::and(&people.iter().map(|m| m.name.as_str()).collect::<Vec<_>>())
}

/// What the button says that takes a pull request out of draft, or asks those it does not ask yet.
pub fn ready_label(draft: bool, to_ask: &[Member]) -> String {
    let who = if to_ask.len() > 2 { format!("{} people", to_ask.len()) } else { names_of(to_ask) };
    match (draft, to_ask.is_empty()) {
        (true, true) => "Mark as ready".into(),
        (true, false) => format!("Mark ready and ask {who}"),
        (false, _) => format!("Ask {who}"),
    }
}

/// Whom a new pull request asks where nobody chose: the host's list, and a list of ours only
/// where it has none or may not say.
pub fn by_default(repo: &RepoRef, forge: &dyn Forge) -> ToAsk {
    if forge.kind() == ProviderKind::Local {
        return ToAsk::nobody(By::Nobody);
    }
    let none = match forge.default_reviewers() {
        Ok(people) if !people.is_empty() => return ToAsk { people, by: By::Host }.without_me(forge),
        Ok(_) => By::Nobody,
        Err(e) => By::Unread(format!("{e:#}")),
    };
    match set_here(repo) {
        set if set.is_empty() => ToAsk::nobody(none),
        people => ToAsk { people, by: By::Setting }.without_me(forge),
    }
}

/// `default_reviewers` of the repository, used or not.
pub fn set_here(repo: &RepoRef) -> Vec<Member> {
    let set = Config::load().ok().and_then(|c| c.picked(repo).map(|p| p.default_reviewers.clone()));
    let one = |r: crate::config::DefaultReviewer| Member {
        handle: format!("@{}", r.name),
        id: r.id,
        name: r.name,
        avatar: None,
    };
    set.unwrap_or_default().into_iter().map(one).collect()
}

fn choice(forge: &dyn Forge, store: &Store, branch: &str) -> Option<ToAsk> {
    let people = store.get(branch)?.reviewers.as_deref()?;
    Some(ToAsk::chosen(people).without_me(forge))
}

/// Whom the first push of `branch` would ask.
pub fn of(git: &Git, forge: &dyn Forge, store: &Store, branch: &str) -> ToAsk {
    choice(forge, store, branch).unwrap_or_else(|| match git.repository() {
        Ok(repo) => by_default(&repo, forge),
        Err(e) => ToAsk::nobody(By::Unread(format!("{e:#}"))),
    })
}

/// Why a push may not open the pull request of `branch`: its plan did not say whom it asks now.
pub(super) fn unseen(forge: &dyn Forge, store: &Store, branch: &str, asks: &Asks) -> Option<String> {
    let Some(planned) = asks.get(branch) else {
        return Some(format!("the plan did not open a pull request from {branch}"));
    };
    let same = choice(forge, store, branch).as_ref() == Some(planned).filter(|a| a.by == By::Chosen);
    (!same).then(|| format!("whom {branch} asks to review it changed after the plan was shown"))
}

/// What is chosen once `who` is asked too, or no longer. The first choice starts from the default
/// ones, and one that comes back to them follows them again, which is `None`.
pub fn rechosen(default: &ToAsk, chosen: Option<&[Member]>, who: &Member, add: bool) -> Option<Vec<Member>> {
    let mut people = chosen.unwrap_or(&default.people).to_vec();
    people.retain(|m| m.id != who.id);
    if add {
        people.push(who.clone());
    }
    let same = people.len() == default.people.len()
        && people.iter().all(|m| default.people.iter().any(|d| d.id == m.id));
    let follows = same && !matches!(default.by, By::Unread(_));
    (!follows).then_some(people)
}

/// Asks `who` too, or no longer, once `branch` is pushed. Answers with what is chosen now and the
/// default ones it was worked out from.
pub fn choose(
    git: &Recording,
    forge: &dyn Forge,
    branch: &str,
    parent: &str,
    who: &Member,
    add: bool,
) -> Result<(Option<Vec<Member>>, ToAsk)> {
    if forge.kind() == ProviderKind::Local {
        bail!("no code host is connected for this repository, so nobody can be asked");
    }
    if add && forge.my_id().as_deref() == Some(&who.id) {
        bail!("{branch} is yours, so somebody else reviews it");
    }
    let default = by_default(&git.repository()?, forge);
    if !Store::load(git)?.is_tracked(branch) {
        track(git, branch, parent)?;
    }
    let mut store = Store::load(git)?;
    let t = store.branches.get_mut(branch).expect("tracked above");
    t.reviewers = rechosen(&default, t.reviewers.as_deref(), who, add);
    let now = t.reviewers.clone();
    let does = if add { "asks" } else { "does not ask" };
    store.save(git, &format!("pr reviewers of {branch}: {does} {}", who.name))?;
    Ok((now, default))
}

/// The ones chosen for the open `pr` whom nobody has asked yet.
pub fn waiting(git: &Git, pr: &PullRequest) -> Result<Vec<Member>> {
    if pr.state != PrState::Open || !pr.author_is_me {
        return Ok(Vec::new());
    }
    let kept = Store::load(git)?.get(&pr.source_branch).and_then(|t| t.reviewers.clone());
    Ok(kept.unwrap_or_default().into_iter().filter(|m| !pr.asks(&m.id)).collect())
}

/// Asks `add` to review the open `pr`, and `remove` no longer. On a draft the host would tell them
/// at once, so there they are kept until it is ready (`ready`).
pub fn change(
    git: Option<&Recording>,
    forge: &dyn Forge,
    pr: &PullRequest,
    add: &[&str],
    remove: &[&str],
) -> Result<Opened> {
    let later = pr.draft && forge.kind().tells_on_drafts();
    let was: Vec<&str> = pr.reviewers.iter().filter_map(|r| r.id.as_deref()).collect();
    let new: Vec<&str> = add.iter().copied().filter(|a| !was.contains(a)).collect();
    let mut ids: Vec<&str> = was.iter().copied().filter(|i| !remove.contains(i)).collect();
    let branch = pr.source_branch.as_str();
    if later && !new.is_empty() {
        let host = forge.kind().label();
        let why =
            format!("#{} is a draft, and {host} tells a reviewer at once; ask them when it is ready", pr.id);
        let Some(git) = git.filter(|_| pr.author_is_me) else { bail!(why) };
        if !Store::load(git)?.is_tracked(branch) {
            super::adopt_onto(git, pr).context(why)?;
        }
    } else {
        ids.extend(&new);
    }
    if let Some(git) = git.filter(|_| !pr.is_strangers())
        && let mut store = Store::load(git)?
        && let Some(t) = store.branches.get_mut(branch)
    {
        let before = t.reviewers.clone().unwrap_or_default();
        let mut kept = before.clone();
        kept.retain(|m| !remove.contains(&m.id.as_str()));
        if later && !new.is_empty() {
            kept.retain(|m| !new.contains(&m.id.as_str()));
            kept.extend(forge.members()?.into_iter().filter(|m| new.contains(&m.id.as_str())));
        }
        if kept != before {
            t.reviewers = Some(kept);
            store.save(git, &format!("reviewers of #{} once it is ready", pr.id))?;
        }
    }
    if ids == was {
        return Ok(Opened { pr: pr.clone(), unasked: Vec::new() });
    }
    let asked = forge.set_reviewers(pr.id, &ids)?;
    let all = if asked.unasked.is_empty() { Vec::new() } else { forge.members().unwrap_or_default() };
    let name = |id: &str| all.iter().find(|m| m.id == id).map(|m| m.name.as_str());
    Ok(Opened { unasked: says(&asked.unasked, name), pr: asked.pr })
}

/// Takes `pr` out of draft, where it is one, and asks the ones `waiting` for it: those a person was
/// shown, whose ids are `named`, or it changes nothing. `pr` as it was shown: where it has other commits by now, goes
/// elsewhere or asks others, nobody said yes to that. A list row that does not know who answered is not held to whom it asks.
pub fn ready(git: Option<&Recording>, forge: &dyn Forge, pr: &PullRequest, named: &[&str]) -> Result<Opened> {
    let waits = git.map_or(Ok(Vec::new()), |g| waiting(g, pr))?;
    let names = if waits.is_empty() { "nobody".into() } else { names_of(&waits) };
    ensure!(
        waits.len() == named.len() && waits.iter().all(|m| named.contains(&m.id.as_str())),
        "marking #{} ready asks {names}, which is not what was shown; open it and look again",
        pr.id
    );
    let mut parts = vec![Part::Onto, Part::Head, Part::Draft];
    parts.extend((!pr.partial).then_some(Part::Asks));
    let read = super::still::read(forge, pr, &parts)?;
    let now = if pr.draft { forge.set_draft(pr.id, false)? } else { read };
    let (Some(git), false) = (git, waits.is_empty()) else {
        return Ok(Opened { pr: now, unasked: Vec::new() });
    };
    let ids: Vec<&str> = waits.iter().map(|m| m.id.as_str()).collect();
    let asked = forge
        .ask(&now, &ids)
        .with_context(|| format!("#{} is ready for review, and asking {names} failed", pr.id))?;
    let forgotten = Store::load(git).and_then(|mut store| {
        if let Some(t) = store.branches.get_mut(&pr.source_branch) {
            t.reviewers = None;
        }
        store.save(git, &format!("#{} asks {names}", pr.id))
    });
    if let Err(e) = forgotten {
        tracing::warn!(target: "murdock::stack", "#{}: its reviewers are asked and still kept: {e:#}", pr.id);
    }
    let name = |id: &str| waits.iter().find(|m| m.id == id).map(|m| m.name.as_str());
    Ok(Opened { unasked: says(&asked.unasked, name), pr: asked.pr })
}

/// Whom the host would not ask, those it gave one reason for in one sentence.
pub fn says<'a>(unasked: &[Unasked], name: impl Fn(&str) -> Option<&'a str>) -> Vec<String> {
    let mut by: Vec<(&str, Vec<&str>)> = Vec::new();
    for u in unasked {
        let who = name(&u.id).unwrap_or(&u.id);
        match by.iter_mut().find(|(why, _)| *why == u.why) {
            Some((_, all)) => all.push(who),
            None => by.push((&u.why, vec![who])),
        }
    }
    by.into_iter()
        .map(|(why, all)| {
            let were = if all.len() == 1 { "was" } else { "were" };
            format!("{} {were} not asked to review it: {why}", crate::text::and(&all))
        })
        .collect()
}
