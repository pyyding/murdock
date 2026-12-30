use crate::now;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use super::{Store, shared_branches};
use crate::forge::cache::is_unasked;
use crate::forge::filter::{Filter, Status};
use crate::forge::{Forge, ProviderKind, PullRequest};
use crate::git::{Git, Refs};

pub const ASK_AGAIN: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    pub source: &'a str,
    pub destination: &'a str,
    pub open: bool,
    pub stacked: bool,
}

impl<'a> Item<'a> {
    /// An open pull request. As in the window's rows, a stack somebody built here is one whoever else goes into it.
    pub fn of(pr: &'a PullRequest, store: &Store, refs: &Refs) -> Self {
        let onto = pr.destination_branch.as_str();
        let stacked = store.is_tracked(onto)
            && refs.anywhere(onto)
            && store.children(onto).iter().any(|child| refs.exists(child));
        Self { source: &pr.source_branch, destination: onto, open: true, stacked }
    }
}

#[derive(Debug, Default)]
pub struct Memo {
    shared: Shared,
    asked: HashMap<String, Life>,
    /// Those that a merge was found to leave.
    stayed: HashSet<String>,
    /// Whether the host deletes what merged by a setting of its own, and when it said so.
    itself: Option<(u64, bool)>,
}

/// What the host protects, as it last said, and when it was last asked.
#[derive(Debug, Default)]
struct Shared {
    said: Option<(u64, Vec<String>)>,
    asked: u64,
}

/// What merged into a branch and from it, as far as that was needed.
#[derive(Debug, Clone, Default)]
struct Life {
    at: u64,
    /// Two or more did.
    into: bool,
    from: Option<Vec<u64>>,
}

impl Memo {
    pub fn found(&self) -> Vec<(String, &'static str)> {
        let mut out: Vec<(String, &'static str)> = Vec::new();
        for b in self.shared.said.iter().flat_map(|(_, v)| v) {
            out.push((b.clone(), "host settings"));
        }
        let mut history: Vec<&String> =
            self.asked.iter().filter(|(_, life)| life.promoted(None)).map(|(b, _)| b).collect();
        history.sort();
        for b in history {
            if !out.iter().any(|(o, _)| o == b) {
                out.push((b.clone(), "pull requests merged into it"));
            }
        }
        out
    }
}

pub fn named(patterns: &[String], branch: &str) -> bool {
    patterns.iter().any(|p| {
        let p = p.trim();
        p == branch
            || (p.contains(['*', '?', '['])
                && globset::Glob::new(p).is_ok_and(|g| g.compile_matcher().is_match(branch)))
    })
}

pub(crate) fn mark(
    rows: &mut [super::BranchInfo],
    forge: Option<&dyn Forge>,
    mine: &[String],
    memo: &Mutex<Memo>,
) {
    let items: Vec<_> = rows
        .iter()
        .map(|i| Item {
            source: &i.branch,
            destination: i.parent.as_deref().unwrap_or_default(),
            open: i.pr.as_ref().is_some_and(|p| p.state == crate::forge::PrState::Open),
            stacked: i.stacked,
        })
        .collect();
    let found = bases(forge, mine, memo, &items);
    for row in rows {
        row.base |= found.contains(&row.branch);
    }
}

pub fn bases(
    forge: Option<&dyn Forge>,
    mine: &[String],
    memo: &Mutex<Memo>,
    items: &[Item<'_>],
) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut candidates: Vec<&Item<'_>> = items
        .iter()
        .filter(|i| items.iter().any(|o| o.destination == i.source && o.source != i.source))
        .collect();
    candidates.dedup_by_key(|i| i.source);
    if candidates.is_empty() {
        return out;
    }
    let forge = forge.filter(|_| !is_unasked());
    let shared = match forge {
        Some(f) => shared(f, memo).unwrap_or_default(),
        None if is_unasked() => {
            let memo = memo.lock().unwrap_or_else(|e| e.into_inner());
            memo.shared.said.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
        }
        None => Vec::new(),
    };
    let mut ask = Vec::new();
    for c in candidates {
        if named(mine, c.source) || named(&shared, c.source) {
            out.insert(c.source.to_string());
            continue;
        }
        if items.iter().any(|o| o.destination == c.source && o.stacked) {
            continue;
        }
        ask.push(*c);
    }
    let answers = crate::work::each("bases", usize::MAX, &ask, |c| {
        let life = life(forge, memo, c.source, From::of(c.open))?;
        // One that is not open is no promotion, whatever merged from it.
        Some(life.into || (c.open && life.promoted(None)))
    });
    for (c, base) in ask.iter().zip(answers) {
        if base.ok().flatten() == Some(true) {
            out.insert(c.source.to_string());
        }
    }
    out
}

/// Why a branch stays though it merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stays {
    Base,
    /// This host could not say whether it is one.
    NotKnown(ProviderKind),
    /// A person merged it so. What sat on it goes on all the same.
    Kept,
}

/// The branches that stay, each with why.
pub type Stay = std::collections::BTreeMap<String, Stays>;

impl Stays {
    pub fn says(self, branch: &str) -> String {
        match self {
            Stays::Base => format!("{branch} stays, because others build on it"),
            Stays::NotKnown(host) => {
                format!("{branch} stays, as {} could not say whether others build on it", host.label())
            }
            Stays::Kept => format!("{branch} stays, as you kept it. Delete {branch} when you do not need it"),
        }
    }
}

/// Which of the branches that merge are bases, and so stay, here and on the host (`docs/stacking-model.md` 17).
pub struct Keep<'a> {
    forge: &'a dyn Forge,
    named: Vec<String>,
    /// Tracked here by hand: a link in a stack, whatever merged into it.
    links: HashSet<String>,
    /// Those a person kept, each with the pull request that merged.
    kept: std::collections::BTreeMap<String, u64>,
    own: Mutex<Memo>,
}

impl<'a> Keep<'a> {
    pub fn of(git: &Git, forge: &'a dyn Forge) -> anyhow::Result<Self> {
        let store = Store::load(git)?;
        let links = store.branches.into_iter().filter(|(_, t)| !t.adopted).map(|(b, _)| b);
        Ok(Self { links: links.collect(), kept: store.kept, ..Self::named(forge, shared_branches(git)) })
    }

    /// Without a checkout. `named`: the bases of the settings.
    pub fn named(forge: &'a dyn Forge, named: Vec<String>) -> Self {
        Self { forge, named, links: HashSet::new(), kept: Default::default(), own: Mutex::default() }
    }

    /// With the bases a session has at hand, which may be newer than the settings on the disk.
    pub fn and(mut self, named: Vec<String>) -> Self {
        self.named.extend(named);
        self
    }

    fn memo(&self) -> &Mutex<Memo> {
        self.forge.bases_memo().unwrap_or(&self.own)
    }

    /// Why `branch` stays once `pr` of it merges, or merged. `None`: it goes, as it always did.
    pub fn why(&self, branch: &str, pr: Option<u64>) -> Option<Stays> {
        if named(&self.named, branch) {
            return Some(Stays::Base);
        }
        if self.forge.kind() == ProviderKind::Local {
            return None;
        }
        let not_known = Some(Stays::NotKnown(self.forge.kind()));
        match self.protected(branch) {
            None => return not_known,
            Some(true) => return Some(Stays::Base),
            Some(false) if self.links.contains(branch) => return None,
            Some(false) => {}
        }
        let asks = (!is_unasked()).then_some(self.forge);
        let Some(life) = life(asks, self.memo(), branch, From::of(pr.is_some())) else { return not_known };
        // Without a pull request nothing opened it again.
        let base = life.into || (pr.is_some() && life.promoted(pr));
        if base {
            self.held().stayed.insert(branch.to_string());
        }
        base.then_some(Stays::Base)
    }

    /// Why `branch` stays now that `pr` of it merged, also where a person kept it. `None` for `pr`: no host says which.
    pub fn why_merged(&self, branch: &str, pr: Option<u64>) -> Option<Stays> {
        let kept = || self.kept.get(branch).is_some_and(|of| pr.is_none_or(|pr| pr == *of));
        match kept() && !self.is_known_base(branch) {
            true => Some(Stays::Kept),
            false => self.why(branch, pr),
        }
    }

    /// Asks the host now what `why_of` needs of each of `branches` as it merges, side by side, so that it has it at
    /// hand.
    pub fn ask_ahead<'b>(&self, rows: &[super::BranchInfo], branches: impl Iterator<Item = &'b str>) {
        let known = |b: &str| named(&self.named, b) || rows.iter().any(|i| i.branch == b && i.base);
        let ask: Vec<&str> = branches.filter(|b| !known(b)).collect();
        if ask.is_empty() || is_unasked() || self.forge.kind() == ProviderKind::Local {
            return;
        }
        // One request for all of them, so it comes before they part.
        let open = |b: &&str| self.protected(b) == Some(false) && !self.links.contains(*b);
        let ask: Vec<&str> = ask.into_iter().filter(open).collect();
        crate::work::each("bases", 8, &ask, |b| life(Some(self.forge), self.memo(), b, From::AtOnce));
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Memo> {
        self.memo().lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `None` where the host could not say lately.
    fn protected(&self, branch: &str) -> Option<bool> {
        shared(self.forge, self.memo())?;
        let held = self.held();
        let (at, all) = held.shared.said.as_ref()?;
        let is = named(all, branch);
        (is || is_unasked() || now() - at < ASK_AGAIN.as_secs()).then_some(is)
    }

    /// The same of one that the list has a row of, which may say so already.
    pub fn why_of(&self, rows: &[super::BranchInfo], branch: &str, pr: Option<u64>) -> Option<Stays> {
        match rows.iter().any(|i| i.branch == branch && i.base) {
            true => Some(Stays::Base),
            false => self.why(branch, pr),
        }
    }

    /// Whether the host deletes a branch that merged whatever it is asked. `None`: it could not say.
    pub fn deletes_itself(&self) -> Option<bool> {
        if self.forge.kind() != ProviderKind::GitHub {
            return Some(false);
        }
        let held = self.held().itself;
        if is_unasked() || held.is_some_and(|(at, _)| now() - at < ASK_AGAIN.as_secs()) {
            return held.map(|(_, says)| says);
        }
        let says = self.forge.deletes_merged_itself().map_err(|e| {
            tracing::debug!(target: "murdock::ui", "whether the host deletes what merged: {e:#}");
        });
        let says = says.ok()?;
        self.held().itself = Some((now(), says));
        Some(says)
    }

    /// What is kept without asking the host, as others build on it or as a person kept it.
    pub fn stays(&self, branch: &str) -> Option<Stays> {
        let kept = || self.kept.contains_key(branch).then_some(Stays::Kept);
        self.is_known_base(branch).then_some(Stays::Base).or_else(kept)
    }

    /// The same, once the host was asked what it protects: one request for any number of branches.
    pub fn told(&self, branch: &str) -> Option<Stays> {
        self.stays(branch).or_else(|| (self.protected(branch) == Some(true)).then_some(Stays::Base))
    }

    fn is_known_base(&self, branch: &str) -> bool {
        let held = self.held();
        named(&self.named, branch)
            || held.shared.said.as_ref().is_some_and(|(_, shared)| named(shared, branch))
            || (!self.links.contains(branch) && held.stayed.contains(branch))
    }

    /// Whether others build on it, by the settings and what the host protects. `None`: the host could not say.
    pub fn is_base(&self, branch: &str) -> Option<bool> {
        if self.is_known_base(branch) { Some(true) } else { self.protected(branch) }
    }
}

/// What the host protects, by its last answer where it gives none now. `None`: it never said.
fn shared(forge: &dyn Forge, memo: &Mutex<Memo>) -> Option<Vec<String>> {
    let held = || memo.lock().unwrap_or_else(|e| e.into_inner());
    let kept = || held().shared.said.as_ref().map(|(_, v)| v.clone());
    let asked = held().shared.asked;
    if is_unasked() || now() - asked < ASK_AGAIN.as_secs() {
        return kept();
    }
    match forge.shared_branches() {
        Ok(v) => held().shared = Shared { said: Some((now(), v)), asked: now() },
        Err(e) => {
            tracing::debug!(target: "murdock::ui", "the host's shared branches: {e:#}");
            held().shared.asked = now();
        }
    }
    kept()
}

impl Life {
    /// Whether it says that it is a base. `this`: a pull request that does not count, as it is the one that merges.
    fn promoted(&self, this: Option<u64>) -> bool {
        self.into || self.from.iter().flatten().any(|id| Some(*id) != this)
    }
}

/// Whether what merged from a branch is needed too.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    No,
    /// Asked only where what merged into it does not settle it.
    After,
    /// Asked beside that: a person waits.
    AtOnce,
}

impl From {
    fn of(needed: bool) -> Self {
        if needed { Self::After } else { Self::No }
    }
}

/// `None`: it is not known, and the host could not say.
fn life(forge: Option<&dyn Forge>, memo: &Mutex<Memo>, branch: &str, needs: From) -> Option<Life> {
    let from = needs != From::No;
    let held = memo.lock().unwrap_or_else(|e| e.into_inner()).asked.get(branch).cloned();
    // What was found holds for the session.
    let stands = |l: &Life| {
        l.into
            || (l.from.as_ref().is_some_and(|f| f.len() > 1))
            || (now() - l.at < ASK_AGAIN.as_secs() && (l.from.is_some() || !from))
    };
    if let Some(life) = held.clone().filter(stands) {
        return Some(life);
    }
    let Some(forge) = forge else {
        return held.filter(|l| l.into || l.from.is_some() || !from);
    };
    let merged = |base: Option<&str>, head: Option<&str>| {
        let filter = Filter {
            states: vec![Status::Merged],
            base: base.map(str::to_owned),
            head: head.map(str::to_owned),
            ..Filter::default()
        };
        let found = forge.list_prs(&filter, 2).map_err(|e| {
            tracing::debug!(target: "murdock::ui", "merged pull requests of {branch}: {e:#}");
        });
        found.ok()
    };
    let at = now();
    let onto_it = || merged(Some(branch), None);
    let from_it = || merged(None, Some(branch));
    let (into, own) = match needs {
        From::AtOnce => crate::work::beside("bases", from_it, onto_it),
        _ => (onto_it(), None),
    };
    let mut life = Life { at, into: into?.len() >= 2, from: None };
    if from && !life.into {
        let own = own.unwrap_or_else(from_it)?.into_iter().filter(|p| !p.is_strangers());
        life.from = Some(own.map(|p| p.id).collect());
    }
    memo.lock().unwrap_or_else(|e| e.into_inner()).asked.insert(branch.to_string(), life.clone());
    Some(life)
}

/// Evidence for the editor only. A likely name never changes where a stack ends.
#[derive(Clone, Default)]
pub struct Choices {
    pub trunk: String,
    pub landing: Option<String>,
    refs_read: bool,
    open: HashMap<String, usize>,
    merged: HashMap<String, usize>,
    names: HashSet<String>,
}

impl Choices {
    pub fn from_rows<'a>(trunk: String, rows: impl IntoIterator<Item = &'a super::BranchInfo>) -> Self {
        let mut choices = Self { trunk, ..Self::default() };
        let mut seen = HashSet::new();
        for row in rows {
            if let Some(pr) = &row.pr
                && pr.state == crate::forge::PrState::Open
                && seen.insert(pr.id)
            {
                *choices.open.entry(pr.destination_branch.clone()).or_default() += 1;
            }
        }
        choices
    }

    pub fn include_refs(&mut self, refs: crate::git::Refs) {
        self.refs_read = true;
        self.names.extend(refs.heads.into_keys());
        self.names.extend(refs.origin.into_keys());
    }

    pub fn include_history(&mut self, history: &super::setup::History) {
        self.merged.clone_from(&history.destinations);
    }

    pub fn missing(&self, pattern: &str) -> bool {
        if !self.refs_read || self.names.contains(pattern) {
            return false;
        }
        if !pattern.contains(['*', '?', '[']) {
            return true;
        }
        let Ok(glob) = globset::Glob::new(pattern) else { return true };
        let matcher = glob.compile_matcher();
        !self.names.iter().any(|b| matcher.is_match(b))
    }

    pub fn reason(&self, name: &str) -> Option<String> {
        if self.landing.as_deref() == Some(name) {
            return Some(format!("This stack merges into {name}."));
        }
        let merged = self.merged.get(name).copied().unwrap_or_default();
        let open = self.open.get(name).copied().unwrap_or_default();
        if merged > 1 {
            return Some(format!("{merged} recent pull requests merged into {name}."));
        }
        if open > 1 {
            return Some(format!("{open} open pull requests target {name}."));
        }
        if merged == 1 && open == 1 {
            return Some(format!("One pull request merged into {name}. Another is open."));
        }
        None
    }

    pub fn ranked(&self) -> Vec<String> {
        let mut names: Vec<_> = self
            .names
            .iter()
            .filter(|b| !b.is_empty() && **b != self.trunk && *b != "HEAD")
            .filter(|b| conventional(b) || self.reason(b).is_some())
            .cloned()
            .collect();
        names.sort_unstable();
        names.sort_by_key(|name| {
            let count =
                self.merged.get(name).copied().unwrap_or(0) + self.open.get(name).copied().unwrap_or(0);
            std::cmp::Reverse((self.landing.as_ref() == Some(name), count, conventional(name)))
        });
        names
    }
}

fn conventional(branch: &str) -> bool {
    matches!(branch, "test" | "develop" | "staging" | "release") || branch.starts_with("release/")
}

pub fn parse(input: &str, trunk: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    input
        .split([',', ' ', '\n'])
        .map(str::trim)
        .filter(|b| !b.is_empty() && *b != trunk && seen.insert(*b))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::fake::FakeForge;
    use crate::forge::fake::opens;
    use crate::forge::{PrState, ProviderKind};

    fn pr(f: &FakeForge, source: &str, destination: &str) {
        f.create_pr(&opens(source, destination)).unwrap();
    }

    fn merged(f: &FakeForge, source: &str, destination: &str) {
        pr(f, source, destination);
        f.set_state(source, PrState::Merged);
    }

    fn item<'a>(source: &'a str, destination: &'a str) -> Item<'a> {
        Item { source, destination, open: true, stacked: false }
    }

    fn promotion(f: &FakeForge) -> Vec<Item<'static>> {
        pr(f, "feature/something-cool", "master");
        pr(f, "fix-login", "feature/something-cool");
        vec![item("feature/something-cool", "master"), item("fix-login", "feature/something-cool")]
    }

    const STAYS: Option<Stays> = Some(Stays::Base);

    /// What the list found of one branch is not taken for what a merge of it asks, nor its own merge for an earlier one.
    #[test]
    fn a_merge_counts_no_answer_to_another_question() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        merged(&f, "develop", "main");
        let memo = Mutex::default();
        assert!(life(Some(&f), &memo, "develop", From::No).is_some_and(|l| !l.into));
        assert!(life(Some(&f), &memo, "develop", From::After).unwrap().promoted(None), "it merged before");

        let own = f.list_prs(&Filter::default(), 9).unwrap()[0].id;
        let keep = Keep::named(&f, vec![]);
        assert_eq!(keep.why("develop", Some(own)), None, "its own merge");
        assert_eq!(keep.why("develop", Some(own + 1)), STAYS);
        assert_eq!(Keep::named(&f, vec![]).why("develop", None), None, "it lands and was never opened");
    }

    /// What the host said it protects is kept where it is not asked, or fails.
    #[test]
    fn a_host_that_is_not_asked_takes_nothing_back() {
        let f = FakeForge::new(ProviderKind::GitLab);
        f.set_shared(&["dev*"]);
        let keep = Keep::named(&f, vec![]);
        crate::forge::cache::unasked(|| {
            assert_eq!(keep.why("develop", Some(1)), Some(Stays::NotKnown(ProviderKind::GitLab)));
        });
        assert_eq!(keep.why("develop", Some(1)), STAYS, "asked for the first time now");
        crate::forge::cache::unasked(|| assert_eq!(keep.why("develop", Some(1)), STAYS));
        f.shared_unknown();
        keep.held().shared.asked = 0;
        keep.held().shared.said.as_mut().unwrap().0 = 0;
        assert_eq!(keep.why("develop", Some(1)), STAYS);
        assert_eq!(
            keep.why("fix", Some(2)),
            Some(Stays::NotKnown(ProviderKind::GitLab)),
            "it may be new there"
        );
    }

    #[test]
    fn a_branch_with_no_history_is_a_link() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        let items = promotion(&f);
        assert!(bases(Some(&f), &[], &Mutex::default(), &items).is_empty());
    }

    #[test]
    fn two_merged_onto_it_make_it_a_base_whatever_its_name() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        merged(&f, "old-a", "feature/something-cool");
        merged(&f, "old-b", "feature/something-cool");
        let items = promotion(&f);
        let found = bases(Some(&f), &[], &Mutex::default(), &items);
        assert_eq!(found, HashSet::from(["feature/something-cool".to_string()]));
    }

    #[test]
    fn merged_before_and_open_again_is_a_promotion() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        merged(&f, "feature/something-cool", "master");
        let items = promotion(&f);
        assert!(bases(Some(&f), &[], &Mutex::default(), &items).contains("feature/something-cool"));
    }

    #[test]
    fn the_users_list_names_it_by_name_or_glob() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        let items = promotion(&f);
        for mine in [vec!["feature/something-cool".to_string()], vec!["feature/*".to_string()]] {
            assert!(
                bases(Some(&f), &mine, &Mutex::default(), &items).contains("feature/something-cool"),
                "{mine:?}"
            );
        }
    }

    #[test]
    fn a_stack_the_user_built_keeps_its_link() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        merged(&f, "old-a", "a");
        merged(&f, "old-b", "a");
        let items = vec![item("a", "main"), Item { stacked: true, ..item("b", "a") }];
        assert!(bases(Some(&f), &[], &Mutex::default(), &items).is_empty());
    }

    #[test]
    fn a_host_that_cannot_answer_leaves_a_link_and_is_asked_again() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        merged(&f, "old-a", "feature/something-cool");
        merged(&f, "old-b", "feature/something-cool");
        let items = promotion(&f);
        let memo = Mutex::default();
        f.fail_next("list_prs", 1, "unreachable");
        assert!(bases(Some(&f), &[], &memo, &items).is_empty());
        assert!(bases(Some(&f), &[], &memo, &items).contains("feature/something-cool"));
    }

    #[test]
    fn nothing_landing_on_anything_asks_the_host_nothing() {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        let items = vec![item("a", "main"), item("b", "main")];
        assert!(bases(Some(&f), &[], &Mutex::default(), &items).is_empty());
        assert_eq!(f.calls("list_prs"), 0);
    }

    #[test]
    fn only_observations_can_say_why_a_base_is_missing() {
        let mut c = Choices { trunk: "main".into(), landing: Some("qa".into()), ..Choices::default() };
        c.names.extend(
            ["main", "HEAD", "aaa", "test", "release/may", "qa", "integration", "other"].map(String::from),
        );
        c.open.insert("integration".into(), 5);
        c.merged.insert("other".into(), 3);
        assert_eq!(c.ranked(), ["qa", "integration", "other", "release/may", "test"]);
        assert!(c.reason("qa").unwrap().contains("merges into"));
        assert!(c.reason("test").is_none());
        assert!(c.reason("other").unwrap().contains("3 recent"));
        let bases = parse("main, release/*, qa, qa", "main");
        assert_eq!(bases, ["release/*", "qa"]);
        assert_eq!(
            c.ranked().into_iter().filter(|b| !named(&bases, b)).collect::<Vec<_>>(),
            ["integration", "other", "test"]
        );
    }

    /// Rows as the list holds them: a pull request for each `(source, destination)`.
    fn rows(prs: &[(&str, &str)]) -> Vec<crate::stack::BranchInfo> {
        let f = FakeForge::new(ProviderKind::Bitbucket);
        prs.iter()
            .map(|(source, destination)| {
                pr(&f, source, destination);
                crate::stack::of_pull_request(&f.pr(source), source)
            })
            .collect()
    }

    #[test]
    fn what_targets_a_branch_decides_whether_it_is_offered_not_its_own_pull_request() {
        // A team's `test`: features merge into it, and it has an open pull request to main.
        let team = rows(&[("test", "main"), ("feat-a", "test"), ("feat-b", "test"), ("fix", "feat-b")]);
        let mut c = Choices::from_rows("main".into(), &team);
        c.include_refs(crate::git::Refs::default());
        c.names.extend(["test", "feat-a", "feat-b", "fix", "topic", "release/may"].map(String::from));
        assert_eq!(c.reason("test").unwrap(), "2 open pull requests target test.");
        // One pull request onto a stack's own branch is no reason, and a name alone is none either.
        assert!(c.reason("feat-b").is_none());
        assert!(c.reason("release/may").is_none());
        assert_eq!(c.ranked(), ["test", "release/may"], "a usual name completes what is typed");

        c.merged.insert("topic".into(), 1);
        c.merged.insert("deleted".into(), 12);
        assert!(c.reason("topic").is_none(), "one merge is no pattern");
        c.merged.insert("feat-b".into(), 1);
        assert!(c.reason("feat-b").unwrap().contains("Another is open"));
        assert_eq!(c.ranked(), ["test", "feat-b", "release/may"], "a branch no ref names is never offered");
        assert!(c.missing("tset"));
        assert!(!c.missing("test"));
        assert!(!c.missing("release/*"));
    }
}
