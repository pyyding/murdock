//! What became of every pull request on the host: who closed it, pointed it elsewhere, wrote its words or pushed over its
//! branch. Read before and after each thing anybody does, as `history.rs` reads the heads.

use std::collections::{BTreeMap, BTreeSet};

use murdock_core::forge::{PrState, PullRequest};

type All = BTreeMap<u64, PullRequest>;

pub const CLOSED: &str = "a pull request of somebody else was closed, and no plan named it";
pub const MOVED: &str = "a pull request of somebody else was pointed elsewhere, and no plan named it";
pub const REWRITTEN: &str = "a pull request of somebody else was pushed over, and no plan named it";
pub const CLOSED_CHANGED: &str = "a pull request was closed that somebody changed since the plan";
pub const MOVED_BACK: &str = "a pull request was pointed elsewhere after somebody pointed it";
pub const OVERWRITTEN: &str = "newer words of a pull request were overwritten";
pub const READY_CHANGED: &str = "a pull request was marked ready that somebody changed since the plan";
pub const SAID_OVER: &str = "newer words of a comment were overwritten";

/// What of one somebody changed since the plan was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Of {
    Onto,
    Head,
    Draft,
    Words,
    Asks,
}

/// Whether somebody acts right before a write of ours, past the last read that can hold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Racing {
    No,
    /// The host is answering it.
    Host,
    /// It is a push.
    Push,
}

#[derive(Debug, Clone)]
pub struct Did {
    pub kind: &'static str,
    pub id: u64,
    pub detail: String,
}

impl Did {
    /// A plan names whose it is. That it was changed since is in none.
    fn is_named(&self, says: &[String]) -> bool {
        let of = format!("#{}", self.id);
        let named = |l: &String| {
            let mut at = l.match_indices(&of).map(|(at, _)| &l[at + of.len()..]);
            at.any(|then| !then.starts_with(|c: char| c.is_ascii_digit()))
        };
        [CLOSED, MOVED, REWRITTEN].contains(&self.kind) && says.iter().any(named)
    }
}

#[derive(Debug, Default)]
pub struct Pulls {
    at: All,
    changed: BTreeMap<u64, BTreeSet<Of>>,
    /// Where each went as the plan was read, or as ours pointed it since: pointed back there it is as it was.
    onto: BTreeMap<u64, String>,
    /// Those the host took along itself last, to where the branch they went to merged: no person chose that place.
    carried: BTreeSet<u64>,
    /// What somebody changed as the host was answering a write: nothing can be read after that.
    racing: BTreeMap<u64, BTreeSet<Of>>,
    /// Opened by somebody as a push of ours began.
    fresh: BTreeSet<u64>,
    /// By ours, since the operation began.
    opened: BTreeSet<u64>,
    /// What each comment says, and those that somebody edited since the plan.
    said: BTreeMap<u64, String>,
    edited: BTreeSet<u64>,
    did: Vec<Did>,
    planned: bool,
}

fn by_id(now: Vec<PullRequest>) -> All {
    now.into_iter().map(|p| (p.id, p)).collect()
}

fn other(was: &PullRequest, now: &PullRequest) -> BTreeSet<Of> {
    let asks = |p: &PullRequest| p.reviewers.iter().map(|r| r.id.clone()).collect::<BTreeSet<_>>();
    let words = |p: &PullRequest| (p.title.clone(), p.written().to_string());
    [
        (Of::Onto, was.destination_branch != now.destination_branch),
        // Of one of ours origin says it: the host can hold an older one.
        (Of::Head, was.from_fork && was.source_commit != now.source_commit),
        (Of::Draft, was.draft != now.draft),
        (Of::Words, words(was) != words(now)),
        (Of::Asks, asks(was) != asks(now)),
    ]
    .into_iter()
    .filter_map(|(of, is)| is.then_some(of))
    .collect()
}

/// Whether what went to `from` goes to `to` as each branch on the way merged and is `gone` by the very same act. A host
/// does that (`docs/hosts.md`).
fn is_carried(now: &All, gone: &BTreeSet<String>, from: &str, to: &str) -> bool {
    let (mut at, mut seen) = (from, BTreeSet::new());
    while at != to {
        let merged = now.values().find(|p| p.state == PrState::Merged && p.is_of(at) && gone.contains(at));
        let Some(p) = merged.filter(|_| seen.insert(at)) else { return false };
        at = p.lands_on();
    }
    true
}

impl Pulls {
    pub fn begins(&mut self, now: Vec<PullRequest>, said: BTreeMap<u64, String>) {
        *self = Self { at: by_id(now), said, ..Self::default() };
    }

    /// The comments that differ from `now`, which is what they say from here on.
    fn said_otherwise(&mut self, now: BTreeMap<u64, String>) -> BTreeSet<u64> {
        let was = std::mem::replace(&mut self.said, now);
        was.into_iter().filter(|(id, text)| self.said.get(id) != Some(text)).map(|(id, _)| id).collect()
    }

    pub fn they_say(&mut self, now: BTreeMap<u64, String>) {
        let edited = self.said_otherwise(now);
        self.edited.extend(edited);
    }

    pub fn we_say(&mut self, now: BTreeMap<u64, String>) {
        for id in self.said_otherwise(now).intersection(&self.edited) {
            self.did.push(Did {
                kind: SAID_OVER,
                id: *id,
                detail: format!("comment {id}: {:?}", self.said.get(id)),
            });
        }
    }

    /// What ours did so far is judged. What somebody changed since the plan stays known, where there is one: a clean-up
    /// reads all as it starts. Whether it does.
    pub fn starts(&mut self) -> bool {
        let reads = !std::mem::take(&mut self.planned);
        if reads {
            self.plans();
            self.planned = false;
        }
        (self.did, self.opened) = Default::default();
        reads
    }

    pub fn plans(&mut self) {
        self.planned = true;
        self.changed.clear();
        self.racing.clear();
        self.edited.clear();
        self.carried.clear();
        self.onto = self.at.values().map(|p| (p.id, p.destination_branch.clone())).collect();
    }

    /// `pushed`: the branches of origin that differ. `gone`: those that are no more, with whatever came to them before.
    pub fn theirs(
        &mut self,
        now: Vec<PullRequest>,
        (pushed, gone): (&BTreeSet<String>, &BTreeSet<String>),
        racing: Racing,
    ) {
        let now = by_id(now);
        if racing == Racing::Push {
            self.fresh.extend(now.keys().filter(|id| !self.at.contains_key(id)));
        }
        for (id, p) in &now {
            let Some(was) = self.at.get(id).filter(|was| was.destination_branch != p.destination_branch)
            else {
                continue;
            };
            match is_carried(&now, gone, &was.destination_branch, &p.destination_branch) {
                true => self.carried.insert(*id),
                false => self.carried.remove(id),
            };
        }
        let into = if racing == Racing::Host { &mut self.racing } else { &mut self.changed };
        for (id, p) in &now {
            let mut of = self.at.get(id).map(|was| other(was, p)).unwrap_or_default();
            of.extend((!p.from_fork && pushed.contains(&p.source_branch)).then_some(Of::Head));
            into.entry(*id).or_default().extend(of);
        }
        for p in now.values().filter(|p| self.onto.get(&p.id) == Some(&p.destination_branch)) {
            for all in [&mut self.changed, &mut self.racing] {
                all.entry(p.id).or_default().remove(&Of::Onto);
            }
        }
        for p in now.values().filter(|p| !p.from_fork && gone.contains(&p.source_branch)) {
            for all in [&mut self.changed, &mut self.racing] {
                all.entry(p.id).or_default().remove(&Of::Head);
            }
        }
        self.at = now;
    }

    /// `heads`: the branches that are again at a commit that somebody was shown, as where a push was taken off.
    pub fn is_back(&mut self, heads: &BTreeSet<String>) {
        for p in self.at.values().filter(|p| !p.from_fork && heads.contains(&p.source_branch)) {
            for all in [&mut self.changed, &mut self.racing] {
                all.entry(p.id).or_default().remove(&Of::Head);
            }
        }
    }

    /// `over`: the branches of origin that lost commits by ours.
    pub fn ours(&mut self, now: Vec<PullRequest>, over: &BTreeSet<String>) {
        let now = by_id(now);
        self.opened.extend(now.keys().filter(|id| !self.at.contains_key(id)));
        let mut did = Vec::new();
        for (id, was) in self.at.iter().filter(|(_, was)| was.state == PrState::Open) {
            let p = &now[id];
            let changed = |of: Of| self.changed.get(id).is_some_and(|all| all.contains(&of));
            let mut hold = |kind, detail: String| did.push(Did { kind, id: *id, detail });
            let whose = format!("{}'s #{id} from {}", was.author, was.source_branch);
            if p.state == PrState::Declined {
                // One that takes its place has all of it. Whom a draft asks may be kept until it is ready.
                let lacks = |new: &PullRequest| {
                    let differs = other(p, new);
                    differs.contains(&Of::Words) && changed(Of::Words)
                        || differs.contains(&Of::Draft) && changed(Of::Draft)
                        || differs.contains(&Of::Asks) && changed(Of::Asks) && !new.draft
                };
                let copied = !self.opened.is_empty() && self.opened.iter().all(|id| lacks(&now[id]));
                if copied || changed(Of::Onto) || changed(Of::Head) {
                    hold(CLOSED_CHANGED, format!("{whose}: {:?}", self.changed[id]));
                }
                if !was.author_is_me {
                    hold(CLOSED, whose.clone());
                }
            }
            if p.state == PrState::Open && p.destination_branch != was.destination_branch {
                self.onto.insert(*id, p.destination_branch.clone());
                let carried = self.carried.remove(id);
                let went = format!("{whose}: from {} to {}", was.destination_branch, p.destination_branch);
                // As its host does too with one whose base merged.
                let merged = |q: &PullRequest| q.state == PrState::Merged && q.is_of(&was.destination_branch);
                let follows = now.values().any(merged);
                if changed(Of::Onto) && !follows && !carried {
                    hold(MOVED_BACK, went.clone());
                }
                if !was.author_is_me && !follows {
                    hold(MOVED, went);
                }
            }
            if [(Of::Words, "words"), (Of::Draft, "draft")]
                .iter()
                .any(|(of, _)| other(was, p).contains(of) && changed(*of))
            {
                hold(OVERWRITTEN, whose.clone());
            }
            if was.draft && !p.draft && (changed(Of::Onto) || changed(Of::Head) || changed(Of::Asks)) {
                hold(READY_CHANGED, format!("{whose}: {:?}", self.changed[id]));
            }
            if !was.author_is_me
                && !was.from_fork
                && over.contains(&was.source_branch)
                && !self.fresh.contains(id)
            {
                hold(REWRITTEN, whose);
            }
        }
        self.did.extend(did);
        self.fresh.clear();
        for (id, of) in std::mem::take(&mut self.racing) {
            self.changed.entry(id).or_default().extend(of);
        }
        self.at = now;
    }

    pub fn unnamed(&mut self, says: &[String]) -> Vec<Did> {
        std::mem::take(&mut self.did).into_iter().filter(|d| !d.is_named(says)).collect()
    }
}
