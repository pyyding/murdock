use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use std::borrow::Cow;

use super::{AsOf, Build, BuildState, Forge, MergeStrategy, PullRequest};
use crate::brand::CLI;
pub use crate::flow::Asked;
use crate::git::twelve;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    Open,
    Draft,
    Permission,
    Conflicts,
    Approvals,
    DefaultReviewers,
    CodeOwners,
    NoObjections,
    Builds,
    /// A service outside the host that has to agree. Its answer can be a person's, days later.
    External,
    Threads,
    Tasks,
    UpToDate,
    /// The branch takes merges through the host's queue, and it is not in it.
    Queue,
    /// It is in the host's queue.
    InLine,
    /// Another merge request goes first.
    AnotherFirst,
    /// The project says when it may merge.
    Hours,
    Other(String),
}

impl Rule {
    fn topic(&self) -> &str {
        match self {
            Rule::Open => "whether it is open",
            Rule::Draft => "whether it is a draft",
            Rule::Permission => "whether you may merge it",
            Rule::Conflicts => "conflicts",
            Rule::Approvals => "approvals",
            Rule::DefaultReviewers => "approvals from default reviewers",
            Rule::CodeOwners => "approvals from code owners",
            Rule::NoObjections => "requests for changes",
            Rule::Builds => "required builds",
            Rule::External => "external checks",
            Rule::Threads => "open threads",
            Rule::Tasks => "open tasks",
            Rule::UpToDate => "whether it is up to date",
            Rule::Queue | Rule::InLine => "the host's merge queue",
            Rule::AnotherFirst => "whether another merge request has to merge first",
            Rule::Hours => "whether it may merge at this time",
            Rule::Other(words) => words,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standing {
    Met,
    Waiting,
    Unmet,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub rule: Rule,
    pub standing: Standing,
    pub blocks: bool,
    pub needs: Option<(u64, u64)>,
    pub about: Vec<String>,
}

/// What a pull request's rules come to in one word. Every screen and command takes the word and its
/// colour from here: `Waiting` is amber, `Blocked` is red.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Ready,
    /// Nothing is wrong: somebody has not answered yet, a build still runs, or the merge is another's to make.
    Waiting,
    /// Somebody has to fix something first.
    Blocked,
    Unknown,
}

impl Word {
    pub fn says(self) -> &'static str {
        match self {
            Word::Ready => "Ready",
            Word::Waiting => "Waiting",
            Word::Blocked => "Blocked",
            Word::Unknown => "Not known",
        }
    }
}

impl Check {
    fn of_approvals(&self) -> bool {
        matches!(self.rule, Rule::Approvals | Rule::DefaultReviewers | Rule::CodeOwners)
    }

    /// The word for this rule alone, for its own line.
    pub fn own_word(&self) -> Word {
        match self.standing {
            Standing::Met => Word::Ready,
            Standing::Unknown => Word::Unknown,
            Standing::Waiting => Word::Waiting,
            // No `_` here: a new rule is given its word.
            Standing::Unmet => match self.rule {
                Rule::Approvals | Rule::DefaultReviewers | Rule::CodeOwners => Word::Waiting,
                Rule::Queue | Rule::InLine | Rule::Permission => Word::Waiting,
                Rule::AnotherFirst | Rule::Hours => Word::Waiting,
                Rule::Open | Rule::Draft | Rule::Conflicts | Rule::NoObjections | Rule::Builds => {
                    Word::Blocked
                }
                Rule::External | Rule::Threads | Rule::Tasks | Rule::UpToDate | Rule::Other(_) => {
                    Word::Blocked
                }
            },
        }
    }

    pub fn new(rule: Rule, standing: Standing) -> Self {
        let blocks = matches!(standing, Standing::Unmet | Standing::Waiting);
        Self { rule, standing, blocks, needs: None, about: Vec::new() }
    }

    pub fn says(&self) -> String {
        let met = self.standing == Standing::Met;
        let about =
            if self.about.is_empty() { String::new() } else { format!(": {}", self.about.join(", ")) };
        match (&self.rule, self.standing) {
            (Rule::Other(_), _) | (Rule::Builds | Rule::External | Rule::InLine, Standing::Waiting) => {}
            (Rule::Builds, Standing::Unknown) => return format!("Required builds could not be read{about}"),
            (rule, Standing::Waiting) if self.needs.is_none() => {
                return format!("Still being checked: {}", rule.topic());
            }
            (rule, Standing::Unknown) => return format!("Not known yet: {}", rule.topic()),
            _ => {}
        }
        let of = |one: &str, many: &str| match self.needs {
            Some((need, have)) if !met => {
                format!("Needs {need} {}, has {have}", if need == 1 { one } else { many })
            }
            Some((need, have)) => format!("{have} of {need} {}", if need == 1 { one } else { many }),
            None => String::new(),
        };
        let said = |yes: &str, no: &str| if met { yes.to_string() } else { no.to_string() };
        match &self.rule {
            Rule::Open => said("Open", "Not open"),
            Rule::Draft => said("Not a draft", "It is a draft"),
            Rule::Permission => said("You may merge it", "Somebody with the right must merge it"),
            Rule::Conflicts => said("No conflicts", "It has conflicts"),
            Rule::Approvals if self.needs.is_some() => of("approval", "approvals"),
            Rule::Approvals => said("Approved", "Needs an approval"),
            Rule::DefaultReviewers if self.needs.is_some() => {
                format!("{} from default reviewers", of("approval", "approvals"))
            }
            Rule::DefaultReviewers => {
                said("Default reviewers approved", "Needs approval from default reviewers")
            }
            Rule::CodeOwners => said("Code owners approved", "Needs approval from code owners"),
            Rule::NoObjections => said("Nobody asks for changes", "Changes were asked for"),
            Rule::Builds => match self.standing {
                Standing::Met => "Required builds passed".into(),
                Standing::Waiting => format!("A required build has not finished{about}"),
                _ => format!("A required build has not passed{about}"),
            },
            Rule::External => match self.standing {
                Standing::Met => "External checks passed".into(),
                Standing::Waiting => format!("An external check has not answered{about}"),
                _ => format!("An external check has not passed{about}"),
            },
            Rule::Threads => said("Threads are resolved", "Open threads have to be resolved"),
            Rule::Tasks => said("Tasks are done", "Open tasks have to be done"),
            Rule::UpToDate => said("Up to date", "It has to be brought up to date first"),
            Rule::Queue => said("Goes through the merge queue", "Not in the merge queue yet"),
            Rule::InLine => "In line to merge".into(),
            Rule::AnotherFirst => said("No other goes first", "Another merge request has to merge first"),
            Rule::Hours => said("It may merge at this time", "It may not merge at this time"),
            Rule::Other(words) => format!("{words}{about}"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeRules {
    pub checks: Vec<Check>,
    pub strategies: Option<Vec<MergeStrategy>>,
    pub may_bypass: bool,
    pub auto_merge: Option<bool>,
    /// Whether the host lets me write its title and description (`words::editable`).
    pub may_edit: Option<bool>,
}

impl MergeRules {
    pub fn blocking(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| c.blocks)
    }

    /// These rules as `pr` is judged by them, which is how every screen and command shows them.
    pub fn judged(&self, pr: &PullRequest) -> Judged<'_> {
        Judged::of(Cow::Borrowed(self), pr)
    }

    pub fn refusal(&self) -> Option<String> {
        let why: Vec<String> = self.blocking().map(Check::says).collect();
        (!why.is_empty()).then(|| why.join(". "))
    }

    pub fn stops(&self) -> Option<String> {
        self.refusal().filter(|_| self.over().is_none())
    }

    pub fn over(&self) -> Option<String> {
        let no_account_goes_over =
            |c: &Check| matches!(c.rule, Rule::Open | Rule::Draft | Rule::Permission | Rule::Conflicts);
        self.refusal().filter(|_| self.may_bypass && !self.blocking().any(no_account_goes_over))
    }

    pub fn warnings(&self) -> impl Iterator<Item = String> {
        self.warns(|_| true)
    }

    /// The same without the builds that run, for a page that counts those itself.
    pub fn warnings_but_running(&self) -> impl Iterator<Item = String> {
        self.warns(|c| (&c.rule, c.standing) != (&Rule::Builds, Standing::Waiting))
    }

    fn warns(&self, of: fn(&Check) -> bool) -> impl Iterator<Item = String> {
        let open = move |c: &&Check| !c.blocks && c.standing != Standing::Met && of(c);
        self.checks.iter().filter(open).map(|c| match c.standing {
            Standing::Unknown => c.says(),
            _ => format!("{}. The host merges it anyway", c.says()),
        })
    }

    pub fn can_schedule(&self) -> bool {
        self.auto_merge == Some(false)
            && !self.may_bypass
            && self.only_waits()
            && self.blocking().all(|c| c.rule == Rule::Builds)
            && self.checks.iter().all(|c| c.standing != Standing::Unknown)
    }

    pub fn only_waits(&self) -> bool {
        self.blocking().next().is_some() && self.blocking().all(|c| c.standing == Standing::Waiting)
    }

    /// These rules with the one a pull request tells by itself, whether it is a draft.
    pub fn with_draft(mut self, draft: bool) -> Self {
        self.checks.retain(|c| c.rule != Rule::Draft);
        if draft {
            self.checks.insert(0, Check::new(Rule::Draft, Standing::Unmet));
        }
        self
    }

    /// These rules with a conflict that git found here, whether or not the host has.
    pub fn with_conflict(mut self) -> Self {
        self.checks.retain(|c| c.rule != Rule::Conflicts);
        self.checks.insert(0, Check::new(Rule::Conflicts, Standing::Unmet));
        self
    }

    /// The host is still working out whether it conflicts, so the same question soon says more.
    pub fn still_worked_out(&self) -> bool {
        let pending = |s| matches!(s, Standing::Unknown | Standing::Waiting);
        self.checks.iter().any(|c| c.rule == Rule::Conflicts && pending(c.standing))
    }
}

/// Rules with what a pull request's own reviewers ask for. The word is asked of these alone, so nobody can
/// say "Waiting" while a reviewer asks for changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged<'a>(Cow<'a, MergeRules>);

impl std::ops::Deref for Judged<'_> {
    type Target = MergeRules;

    fn deref(&self) -> &MergeRules {
        &self.0
    }
}

impl<'a> Judged<'a> {
    /// Where approvals are missing while a reviewer asks for changes, waiting alone brings none. A host
    /// without a rule that says so, or that is still at work on it, is given one here.
    pub fn of(mut rules: Cow<'a, MergeRules>, pr: &PullRequest) -> Self {
        let missing = |c: &Check| c.of_approvals() && c.standing == Standing::Unmet;
        if pr.reviewers.iter().any(|r| r.changes_requested)
            && rules.blocking().any(missing)
            && !rules.blocking().any(|c| c.rule == Rule::NoObjections && c.standing == Standing::Unmet)
        {
            let checks = &mut rules.to_mut().checks;
            checks.retain(|c| c.rule != Rule::NoObjections);
            checks.push(Check::new(Rule::NoObjections, Standing::Unmet));
        }
        Self(rules)
    }

    pub fn kept(self) -> Judged<'static> {
        Judged(Cow::Owned(self.0.into_owned()))
    }

    /// The worst word of what is in the way.
    pub fn word(&self) -> Word {
        let has = |w: Word| self.blocking().any(|c| c.own_word() == w);
        let unknown = || self.checks.iter().any(|c| c.own_word() == Word::Unknown);
        match () {
            _ if has(Word::Blocked) => Word::Blocked,
            _ if has(Word::Waiting) => Word::Waiting,
            _ if unknown() => Word::Unknown,
            _ => Word::Ready,
        }
    }
}

/// What a pull request itself says that its rules judge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Facts {
    draft: bool,
    approvals: usize,
    objections: usize,
}

impl Facts {
    fn of(pr: &PullRequest) -> Self {
        Self {
            draft: pr.draft,
            approvals: pr.reviewers.iter().filter(|r| r.approved).count(),
            objections: pr.reviewers.iter().filter(|r| r.changes_requested).count(),
        }
    }
}

/// What the host said a merge takes, when it was asked, and what the pull request said then. Whoever
/// keeps an answer asks `stands` before it shows it as what the host says now.
#[derive(Debug, Clone)]
pub struct Answer {
    pub rules: Option<MergeRules>,
    /// What the builds said of the commit it had, where that was asked too.
    pub newest: Option<(String, super::unbuilt::Newest)>,
    about: Option<Facts>,
    asked: AsOf,
}

impl Answer {
    pub fn of(rules: Option<MergeRules>) -> Self {
        Self { rules, newest: None, about: None, asked: AsOf::asked() }
    }

    /// Asks the host about `id`, and gives the copy of it the question was asked with.
    pub fn ask(forge: &dyn Forge, id: u64) -> (Option<PullRequest>, Self) {
        let unread = Self::of(None);
        let pr = match forge.get_pr(id) {
            Ok(pr) => pr,
            Err(e) => {
                tracing::warn!(target: "murdock::forge", "#{id}: not read, nor what its merge takes: {e:#}");
                return (None, unread);
            }
        };
        let rules = read(forge, &pr);
        let said_draft = rules.iter().flat_map(MergeRules::blocking).any(|c| c.rule == Rule::Draft);
        let about = Facts { draft: pr.draft || said_draft, ..Facts::of(&pr) };
        (Some(pr), Self { rules, about: Some(about), ..unread })
    }

    /// The same for a merge a person is about to press: the builds of its newest commit are asked for beside it.
    pub fn ask_to_merge(
        git: Option<&crate::git::Git>,
        forge: &dyn Forge,
        id: u64,
    ) -> (Option<PullRequest>, Self) {
        let cost = crate::trace::current();
        std::thread::scope(|scope| {
            let builds = crate::work::spawn_scoped(scope, "builds", move || {
                let _billed = cost.map(crate::trace::attach);
                let pr = forge.get_pr(id).ok().filter(|pr| pr.state == super::PrState::Open)?;
                let tip = pr.source_commit.clone()?;
                let (_, newest) = super::unbuilt::look(git, forge, &pr, &tip);
                Some((tip, newest))
            });
            let (pr, answer) = Self::ask(forge, id);
            (pr, Self { newest: builds.join().ok().flatten(), ..answer })
        })
    }

    /// What the builds say of `pr` at the commit it is shown at, where that was asked.
    pub fn newest_of(&self, pr: &PullRequest) -> Option<super::unbuilt::Newest> {
        self.newest.as_ref().filter(|(at, _)| pr.is_at(Some(at))).map(|(_, newest)| *newest)
    }

    /// Nothing done since made it old, and it speaks of `pr` as `pr` is shown now.
    pub fn stands(&self, forge: &dyn Forge, pr: &PullRequest) -> bool {
        !self.is_old(forge, pr.id) && self.about.is_none_or(|about| about == Facts::of(pr))
    }

    pub fn is_old(&self, forge: &dyn Forge, id: u64) -> bool {
        forge.rules_old_since(id).is_after(self.asked)
    }

    /// The host goes on saying this of a pull request that reads as `pr`: its word is taken.
    pub fn taken_for(&mut self, pr: &PullRequest) {
        self.about = Some(Facts::of(pr));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheduled {
    Waiting,
    Merged,
    Cancelled,
}

impl Scheduled {
    pub fn says(self, id: u64) -> String {
        match self {
            Self::Waiting => format!("#{id} will merge when the builds pass. New commits cancel it."),
            Self::Merged => format!("Merged #{id}"),
            Self::Cancelled => format!("Cancelled auto-merge for #{id}"),
        }
    }
}

/// The merge of `pr`, read at `head` and into `into`, that the host is to do once its builds pass:
/// by `prefers`, or the first way that branch takes. Refused where the pull request is another now.
pub fn to_schedule(
    forge: &dyn Forge,
    pr: &PullRequest,
    (head, into): (&str, &str),
    prefers: MergeStrategy,
) -> anyhow::Result<super::MergeRequest> {
    let id = pr.id;
    anyhow::ensure!(
        pr.is_at(Some(head)),
        "#{id} is not at {head} now. Read it again with `{CLI} pr {id} checks`"
    );
    anyhow::ensure!(
        pr.destination_branch == into,
        "#{id} goes into {} now, not {into}. Read it again with `{CLI} pr {id} checks`",
        pr.destination_branch
    );
    let rules = forge.merge_rules(pr)?.filter(MergeRules::can_schedule);
    let rules = rules.with_context(|| {
        format!("#{id} cannot be set to merge by itself now. Look again with `{CLI} pr {id} checks`")
    })?;
    let ways = offered(forge, Some(&rules));
    let strategy =
        ways.iter().find(|m| **m == prefers).or(ways.first()).copied().context("No merge method")?;
    Ok(super::MergeRequest {
        strategy,
        head: pr.source_commit.clone(),
        message: None,
        close_source_branch: false,
        kept: false,
        named: None,
        told: Default::default(),
    })
}

/// Read just before writing. A host may already have moved a child onto the base.
pub(crate) fn destination(forge: &dyn Forge, id: u64, expected: &str, base: &str) -> anyhow::Result<bool> {
    forge.invalidate_pr(id);
    let pr = forge.get_pr(id)?;
    still_open(&pr)?;
    anyhow::ensure!(
        pr.destination_branch == expected || pr.destination_branch == base,
        "#{id} now targets {} instead of {expected}. Review the merge again.",
        pr.destination_branch
    );
    Ok(pr.destination_branch == base)
}

fn still_open(pr: &PullRequest) -> anyhow::Result<()> {
    match pr.state {
        super::PrState::Open => Ok(()),
        super::PrState::Merged => {
            anyhow::bail!("#{} is already merged into {}.", pr.id, pr.lands_on())
        }
        _ => anyhow::bail!("#{} is no longer open.", pr.id),
    }
}

/// Read just before a merge is sent: the host must be about to merge these, bottom first, into `base`.
fn as_planned(forge: &dyn Forge, ids: &[u64], base: &str) -> anyhow::Result<()> {
    let &top = ids.last().context("No pull requests to merge")?;
    let Some(group) = forge.group_of(top)? else {
        anyhow::ensure!(ids.len() == 1, "{} merges one pull request at a time.", forge.kind().label());
        return destination(forge, top, base, base).map(drop);
    };
    let Some(would) = group.through(top) else {
        forge.invalidate_pr(top);
        still_open(&forge.get_pr(top)?)?;
        anyhow::bail!("#{top} is no longer open.");
    };
    if group.base == base && would == ids {
        return Ok(());
    }
    Err(group.differs(forge.kind().label(), ids, base))
}

/// What became of a merge that was asked for. Only what stands under `Landed` or `landed` merged, and
/// each of those was read off the host after its answer.
#[derive(Debug)]
#[must_use]
pub enum Merge {
    /// Every one named, bottom first.
    Landed(Vec<PullRequest>),
    /// The host said no, or it is no longer what the plan read.
    Refused { landed: Vec<PullRequest>, why: anyhow::Error },
    /// The host took the request, or its answer was lost and it shows nothing yet. It may still merge:
    /// `asked` is what is left of the request, to read again. `why` is what kept a second request
    /// from going through, else empty.
    Unknown { landed: Vec<PullRequest>, why: String, asked: Asked },
}

impl Merge {
    /// Not sent: what the plan read no longer holds.
    pub fn refused(why: anyhow::Error) -> Self {
        Self::Refused { landed: Vec::new(), why }
    }

    pub fn landed(&self) -> &[PullRequest] {
        match self {
            Self::Landed(landed) | Self::Refused { landed, .. } | Self::Unknown { landed, .. } => landed,
        }
    }

    /// For a caller that merges one pull request: it, or why it is not merged. `NotKnown` is the
    /// error of a merge the host may still make.
    pub fn one(self) -> anyhow::Result<PullRequest> {
        match self {
            Self::Landed(mut landed) => landed.pop().ok_or_else(|| anyhow::anyhow!("nothing was merged")),
            Self::Refused { why, .. } => Err(why),
            Self::Unknown { why, asked, .. } => Err(NotKnown { why, asked }.into()),
        }
    }

    /// Runs `merge` as a step people watch. Only `Landed` ends it as done.
    pub fn step(title: impl Into<String>, merge: impl FnOnce() -> Self) -> Self {
        let step = crate::progress::step(title);
        let out = merge();
        match &out {
            Self::Landed(_) => step.done(),
            Self::Refused { why, .. } => step.fail(format!("{why:#}")),
            Self::Unknown { .. } => step.asked(),
        }
        out
    }
}

/// A merge that was asked for and may still happen. Nobody may count it, or call it failed.
#[derive(Debug)]
pub struct NotKnown {
    pub why: String,
    pub asked: Asked,
}

impl std::fmt::Display for NotKnown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.asked.says(&self.why))
    }
}

impl std::error::Error for NotKnown {}

/// Merged as the plan said: into `base`, at the commit the plan read. A plan that read none, or a host
/// that does not say where a pull request stands, leaves no commit to compare.
pub fn landed(pr: &PullRequest, base: &str, head: Option<&str>) -> bool {
    pr.state == super::PrState::Merged
        && pr.lands_on() == base
        && head.is_none_or(|head| pr.source_commit.is_none() || pr.is_at(Some(head)))
}

/// The one place a merge becomes "landed". Whatever the host answered, each pull request is read
/// again, bottom first, and the first that is not merged as planned decides what the rest is called.
pub(crate) fn settle(
    forge: &dyn Forge,
    named: &[(u64, Option<&str>)],
    base: &str,
    answer: anyhow::Result<super::MergeAnswer>,
) -> Merge {
    use super::MergeAnswer::{Done, Later, Queued};
    let host = forge.kind().label();
    let mut done = Vec::new();
    for (at, &(id, head)) in named.iter().enumerate() {
        forge.invalidate_pr(id);
        let read = match forge.get_pr(id) {
            Ok(pr) if landed(&pr, base, head) => {
                done.push(pr);
                continue;
            }
            read => read,
        };
        let not_shown = format!("{host} does not show it merged yet");
        let (yet, reason) = match (read, answer) {
            (Ok(pr), _) if pr.state == super::PrState::Merged => {
                let why = match pr.lands_on() == base {
                    false => anyhow::anyhow!("#{id} merged into {}, not {base}.", pr.lands_on()),
                    true => anyhow::anyhow!(
                        "#{id} merged at {}, not at {} as planned.",
                        twelve(pr.source_commit.as_deref().unwrap_or_default()),
                        twelve(head.unwrap_or_default())
                    ),
                };
                return Merge::Refused { landed: done, why };
            }
            (Ok(pr), _) if matches!(pr.state, super::PrState::Declined | super::PrState::Superseded) => {
                return Merge::Refused { landed: done, why: anyhow::anyhow!("#{id} is no longer open.") };
            }
            (_, Err(why)) if !super::ErrorKind::lost(&why) => {
                return Merge::Refused { landed: done, why };
            }
            (_, Err(e)) => (format!("{host} has not answered"), format!("{e:#}")),
            (_, Ok(Queued)) => (format!("{host} put it in the merge queue"), String::new()),
            (_, Ok(Later(reason))) => (not_shown, reason),
            (Err(e), Ok(Done)) => (not_shown, format!("#{id} could not be read after the merge ({e:#}).")),
            (Ok(_), Ok(Done)) => {
                (not_shown, format!("{host} answered that #{id} merged and still shows it open."))
            }
        };
        if !reason.is_empty() {
            tracing::info!(target: "murdock::stack", "the merge of #{id} is not known yet: {reason}");
            crate::progress::note(reason);
        }
        let prs = named[at..].iter().map(|(id, head)| (*id, head.map(str::to_string))).collect();
        return Merge::Unknown {
            landed: done,
            why: String::new(),
            asked: Asked { prs, base: base.to_string(), at: crate::now(), yet: yet.into() },
        };
    }
    Merge::Landed(done)
}

/// What the host shows now of a merge that was asked and not known: the same read as after the
/// request, and nothing is sent. `Unknown` again while the host still shows it open.
pub fn look_again(forge: &dyn Forge, asked: &Asked) -> Merge {
    let named: Vec<(u64, Option<&str>)> = asked.prs.iter().map(|(id, head)| (*id, head.as_deref())).collect();
    let mut looked = settle(forge, &named, &asked.base, Ok(super::MergeAnswer::Later(String::new())));
    if let Merge::Unknown { asked: left, .. } = &mut looked {
        (left.at, left.yet) = (asked.at, asked.yet.clone());
    }
    looked
}

/// All of `ids` merged into `base` before this was asked: what a second press finds.
pub(crate) fn already(forge: &dyn Forge, ids: &[u64], base: &str) -> Option<String> {
    let merged = |id: &u64| {
        forge.invalidate_pr(*id);
        forge.get_pr(*id).is_ok_and(|pr| landed(&pr, base, None))
    };
    let names: Vec<String> = ids.iter().map(|id| format!("#{id}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let verb = if ids.len() == 1 { "is" } else { "are" };
    (!ids.is_empty() && ids.iter().all(merged))
        .then(|| format!("{} {verb} already merged into {base}.", crate::text::and(&names)))
}

/// One pull request, the way every caller merges one: checked against the plan, sent, read back.
pub fn merge_into(forge: &dyn Forge, id: u64, into: &str, request: &super::MergeRequest) -> Merge {
    merge_into_if(forge, id, into, request, || Ok(()))
}

/// The same, where `still` holds once the host has been read and before it is told.
pub(crate) fn merge_into_if(
    forge: &dyn Forge,
    id: u64,
    into: &str,
    request: &super::MergeRequest,
    still: impl Fn() -> anyhow::Result<()>,
) -> Merge {
    let ready = super::unsent(as_planned(forge, &[id], into)).and_then(|()| says_head(forge, id, request));
    if let Err(why) = ready.and_then(|()| still()) {
        return Merge::refused(why);
    }
    sent(forge, &[(id, request.head.as_deref())], into, request, |held| forge.merge(id, held))
}

/// Without the commit nobody can tell whether what merges is what was read.
fn says_head(forge: &dyn Forge, id: u64, request: &super::MergeRequest) -> anyhow::Result<()> {
    let host = forge.kind().label();
    anyhow::ensure!(
        request.head.as_deref().is_some_and(|head| !head.is_empty()),
        "{host} does not say which commit #{id} is at, so it is not merged here. Merge it on {host}"
    );
    Ok(())
}

fn sent(
    forge: &dyn Forge,
    named: &[(u64, Option<&str>)],
    base: &str,
    request: &super::MergeRequest,
    send: impl FnOnce(&super::MergeRequest) -> anyhow::Result<super::MergeAnswer>,
) -> Merge {
    let apart = request.close_source_branch && !forge.capabilities().deletes_source_on_merge;
    let mut held = held_to(request, named, base);
    held.close_source_branch &= !apart;
    let stays = match held.close_source_branch {
        true => stays_for_others(forge, named),
        false => None,
    };
    if let Some(why) = stays {
        held.close_source_branch = false;
        crate::progress::note(why);
    }
    let merge = settle(forge, named, base, send(&held));
    if apart && !matches!(merge, Merge::Unknown { .. }) {
        delete_landed(forge, named, merge.landed());
    }
    merge
}

/// How many merge requests GitLab moves off the branch that its merge deletes.
const GITLAB_MOVES: usize = 4;

/// The open pull request of somebody else that is left on a branch that is gone, where the host deletes `branch` as it
/// merges (`docs/hosts.md`). `lands`: those that merge along with it.
pub(crate) fn left_on<'a>(
    kind: super::ProviderKind,
    open: &'a [PullRequest],
    branch: &str,
    lands: &dyn Fn(&PullRequest) -> bool,
) -> Option<&'a PullRequest> {
    use super::ProviderKind::{Bitbucket, GitHub, GitLab, Local};
    let goes = || open.iter().filter(|p| p.destination_branch == branch && !lands(p));
    let moved = |p: &PullRequest| match kind {
        GitHub => true,
        GitLab => !p.from_fork && goes().filter(|p| !p.from_fork).count() <= GITLAB_MOVES,
        Bitbucket | Local => false,
    };
    goes().find(|p| !p.author_is_me && !moved(p))
}

/// Why the host is not asked to delete the branches of `named` as they merge.
fn stays_for_others(forge: &dyn Forge, named: &[(u64, Option<&str>)]) -> Option<String> {
    let host = forge.kind().label();
    let on = || {
        let open = forge.list_open_prs()?;
        let lands = |p: &PullRequest| named.iter().any(|(id, _)| *id == p.id);
        for (id, _) in named {
            let b = &forge.get_pr(*id)?.source_branch;
            if let Some(on) = left_on(forge.kind(), &open, b, &lands) {
                return Ok(Some(format!("{b} stays on {host} while #{} goes to it", on.id)));
            }
        }
        anyhow::Ok(None)
    };
    on().unwrap_or_else(|e| {
        Some(format!("The branch stays on {host}, which did not say what goes to it: {e:#}"))
    })
}

/// The branches of `landed`, on a host that deletes none as it merges.
fn delete_landed(forge: &dyn Forge, named: &[(u64, Option<&str>)], landed: &[PullRequest]) {
    let gone = landed.iter().rev().filter(|pr| !pr.from_fork).map(|pr| {
        delete_merged(forge, pr, named.iter().find(|(id, _)| *id == pr.id).and_then(|(_, head)| *head))
    });
    let stay: Vec<String> = gone.filter_map(Result::err).collect();
    if !stay.is_empty() {
        crate::progress::note(stay.join(". "));
    }
}

/// Deletes the branch of `pr`, which merged at `head`, or says why it stays. One that an open pull request still goes
/// to does, as such a host may close that one with it (`docs/hosts.md`).
pub(crate) fn delete_merged(
    forge: &dyn Forge,
    pr: &PullRequest,
    head: Option<&str>,
) -> std::result::Result<(), String> {
    delete_merged_by(forge, pr, head, |head| forge.delete_merged(pr.id, head))
}

/// The same, with `delete` to do it.
pub(crate) fn delete_merged_by(
    forge: &dyn Forge,
    pr: &PullRequest,
    head: Option<&str>,
    delete: impl FnOnce(&str) -> anyhow::Result<()>,
) -> std::result::Result<(), String> {
    let b = &pr.source_branch;
    let gone = forge.open_into(b).and_then(|on| match (on.first(), head) {
        (Some(on), _) => Err(anyhow::anyhow!("#{on} goes to it")),
        (None, None) => Err(anyhow::anyhow!("the commit that merged is not known")),
        (None, Some(head)) => delete(head),
    });
    gone.map_err(|why| {
        tracing::warn!(target: "murdock::http", "{b} not deleted after its merge: {why:#}");
        format!("{b} stays on {}: {why:#}", forge.kind().label())
    })
}

/// `request`, which the host's own last read before it is sent is held to as well.
fn held_to(request: &super::MergeRequest, named: &[(u64, Option<&str>)], base: &str) -> super::MergeRequest {
    let prs = named.iter().map(|(id, head)| (*id, head.map(str::to_string))).collect();
    let named = super::Named { into: base.to_string(), prs };
    super::MergeRequest { named: Some(named), ..request.clone() }
}

/// One request for the whole group, on a host that merges a stack that way. Each is named with the
/// commit the plan read, bottom first.
pub fn merge_stack(
    forge: &dyn Forge,
    named: &[(u64, Option<&str>)],
    base: &str,
    request: &super::MergeRequest,
) -> Merge {
    let ids: Vec<u64> = named.iter().map(|(id, _)| *id).collect();
    if let Err(why) = super::unsent(as_planned(forge, &ids, base)) {
        return Merge::refused(why);
    }
    let top = ids.last().copied().unwrap_or_default();
    sent(forge, named, base, request, |held| forge.merge_stack(top, held))
}

pub(crate) fn schedule(
    forge: &dyn Forge,
    id: u64,
    into: &str,
    request: &super::MergeRequest,
    still: impl Fn() -> anyhow::Result<()>,
) -> anyhow::Result<Scheduled> {
    forge.invalidate_pr(id);
    let pr = super::unsent(forge.get_pr(id))?;
    anyhow::ensure!(
        pr.state == super::PrState::Open
            && !pr.draft
            && pr.is_at(request.head.as_deref())
            && pr.destination_branch == into,
        "#{id} changed. Read it again before merging"
    );
    let rules = super::unsent(forge.merge_rules(&pr))?;
    anyhow::ensure!(
        rules.as_ref().is_some_and(MergeRules::can_schedule)
            && offered(forge, rules.as_ref()).contains(&request.strategy),
        "The merge requirements for #{id} changed. Check them again"
    );
    still()?;
    match forge.schedule_merge(id, request)? {
        true => Ok(Scheduled::Merged),
        false => Ok(Scheduled::Waiting),
    }
}

/// Takes back `schedule`.
pub(crate) fn cancel_schedule(forge: &dyn Forge, id: u64) -> anyhow::Result<()> {
    forge.cancel_auto_merge(id)
}

pub fn read(forge: &dyn Forge, pr: &PullRequest) -> Option<MergeRules> {
    forge.merge_rules(pr).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::forge", "#{}: what its merge takes was not read: {e:#}", pr.id);
        None
    })
}

/// What a merge of `id` takes, none where it is not open. It is asked beside the pull request where one is known from
/// before, and once more where that one was at another commit, went elsewhere, or the answer is older than a change.
pub fn beside(forge: &dyn Forge, id: u64) -> Option<Judged<'static>> {
    let open = |pr: &PullRequest| pr.state == super::PrState::Open;
    let listed = || forge.list_open_prs().ok()?.into_iter().find(|pr| pr.id == id);
    let known = super::cache::unasked(|| forge.get_pr(id).ok().or_else(listed)).filter(open);
    std::thread::scope(|both| {
        let early = known.map(|was| {
            crate::work::spawn_scoped(both, "rules", move || {
                let unread = Answer::of(None);
                (Answer { rules: read(forge, &was), ..unread }, was)
            })
        });
        let pr = forge.get_pr(id).ok().filter(open);
        let early = early.and_then(|early| early.join().ok());
        let pr = pr?;
        let same = |was: &PullRequest| {
            was.destination_branch == pr.destination_branch
                && (was.source_commit == pr.source_commit || was.is_at(pr.source_commit.as_deref()))
        };
        let rules = match early {
            Some((answer, was)) if same(&was) && !answer.is_old(forge, id) => answer.rules,
            early => {
                // Else the kept answer about the other commit or branch is given again.
                if early.is_some_and(|(_, was)| !same(&was)) {
                    forge.forget_builds(id);
                }
                read(forge, &pr)
            }
        };
        Some(rules?.judged(&pr).kept())
    })
}

pub fn offered(forge: &dyn Forge, rules: Option<&MergeRules>) -> Vec<MergeStrategy> {
    match rules.and_then(|r| r.strategies.as_ref()).filter(|s| !s.is_empty()) {
        Some(own) => own.clone(),
        None => forge.capabilities().merge_strategies,
    }
}

use murdock_bitbucket::types::{MergeCheck, MergeChecks};

pub fn of_bitbucket(said: &MergeChecks) -> Vec<Check> {
    said.values.iter().filter_map(bitbucket_check).collect()
}

fn bitbucket_check(c: &MergeCheck) -> Option<Check> {
    let standing = match c.status.as_str() {
        "PASSED" => Standing::Met,
        "PENDING" => Standing::Waiting,
        "FAILED" => Standing::Unmet,
        "SKIPPED" => return None,
        _ => Standing::Unknown,
    };
    let name = |k: &str| c.check.as_ref().and_then(|v| v.get(k)).and_then(|v| v.as_str());
    let rule = match c.kind.as_str() {
        "pullrequest_state_check" if c.state.as_deref() == Some("DRAFT") => Rule::Draft,
        "pullrequest_state_check" => Rule::Open,
        "current_user_permission_check" => Rule::Permission,
        "git_mergeability_check" => Rule::Conflicts,
        "merge_queue_check" => Rule::Queue,
        "standard_merge_check" => standard(name("kind").unwrap_or_default()),
        _ => Rule::Other(c.message.clone().unwrap_or_else(|| {
            format!("The repository requires {}", name("name").unwrap_or("a check of its own"))
        })),
    };
    let number =
        |v: &Option<serde_json::Value>| v.as_ref()?.as_object()?.values().find_map(serde_json::Value::as_u64);
    Some(Check {
        rule,
        standing,
        blocks: c.blocking,
        needs: number(&c.requirement).zip(number(&c.observed)),
        about: Vec::new(),
    })
}

fn standard(kind: &str) -> Rule {
    let has = |w: &str| kind.contains(w);
    if has("default_reviewer") {
        Rule::DefaultReviewers
    } else if has("change") && has("request") {
        Rule::NoObjections
    } else if has("approval") {
        Rule::Approvals
    } else if has("build") {
        Rule::Builds
    } else if has("task") {
        Rule::Tasks
    } else if has("comment") {
        Rule::Threads
    } else if has("behind") {
        Rule::UpToDate
    } else {
        let words = kind.replace('_', " ");
        Rule::Other(format!("The repository requires {}", if words.is_empty() { "a check" } else { &words }))
    }
}

use serde_json::Value;

pub const GITHUB: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){squashMergeAllowed mergeCommitAllowed rebaseMergeAllowed pullRequest(number:$number){state isDraft mergeable mergeStateStatus reviewDecision viewerCanMergeAsAdmin viewerCanUpdate isMergeQueueEnabled isInMergeQueue baseRef{refUpdateRule{requiredApprovingReviewCount requiresCodeOwnerReviews requiresConversationResolution requiresLinearHistory requiredStatusCheckContexts}} latestOpinionatedReviews(first:100,writersOnly:true){nodes{state}} reviewThreads(first:100){nodes{isResolved}} commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{__typename ... on CheckRun{name status conclusion isRequired(pullRequestNumber:$number)} ... on StatusContext{context state isRequired(pullRequestNumber:$number)}}}}}}}}}}";

pub fn of_github(data: &Value, rules: &Value, builds: Option<&[Build]>) -> Option<MergeRules> {
    let repo = data.get("repository")?;
    let pr = repo.get("pullRequest").filter(|p| p.is_object())?;
    let text = |k: &str| pr.get(k).and_then(Value::as_str).unwrap_or_default();
    let yes = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    let nodes = |v: Option<&Value>| v.and_then(Value::as_array).cloned().unwrap_or_default();
    let set = |kind: &str| -> Vec<Value> {
        let all = rules.as_array().into_iter().flatten();
        all.filter(|r| r.get("type").and_then(Value::as_str) == Some(kind))
            .map(|r| r.get("parameters").cloned().unwrap_or_default())
            .collect()
    };
    let protects = pr.pointer("/baseRef/refUpdateRule").cloned().unwrap_or_default();
    let reviews = set("pull_request");
    let state = text("mergeStateStatus");
    let mut checks = Vec::new();

    if text("state") != "OPEN" {
        checks.push(Check::new(Rule::Open, Standing::Unmet));
        return Some(MergeRules { checks, ..Default::default() });
    }
    if yes(pr, "isDraft") {
        checks.push(Check::new(Rule::Draft, Standing::Unmet));
    }
    match text("mergeable") {
        "CONFLICTING" => checks.push(Check::new(Rule::Conflicts, Standing::Unmet)),
        "UNKNOWN" => checks.push(Check { blocks: false, ..Check::new(Rule::Conflicts, Standing::Unknown) }),
        _ => checks.push(Check::new(Rule::Conflicts, Standing::Met)),
    }

    let need = reviews
        .iter()
        .filter_map(|p| p.get("required_approving_review_count").and_then(Value::as_u64))
        .chain(protects.get("requiredApprovingReviewCount").and_then(Value::as_u64))
        .max()
        .unwrap_or(0);
    let have = nodes(pr.pointer("/latestOpinionatedReviews/nodes"))
        .iter()
        .filter(|r| r.get("state").and_then(Value::as_str) == Some("APPROVED"))
        .count() as u64;
    let decision = text("reviewDecision");
    if decision == "CHANGES_REQUESTED" {
        checks.push(Check::new(Rule::NoObjections, Standing::Unmet));
    }
    if need > 0 || decision == "REVIEW_REQUIRED" {
        let met = decision == "APPROVED" || (decision != "REVIEW_REQUIRED" && have >= need);
        let misses_code_owners = !met && have >= need && need > 0;
        let rule = if misses_code_owners { Rule::CodeOwners } else { Rule::Approvals };
        let needs = (need > 0 && rule == Rule::Approvals).then_some((need, have));
        checks.push(Check { needs, ..Check::new(rule, if met { Standing::Met } else { Standing::Unmet }) });
    }

    if yes(&protects, "requiresConversationResolution")
        || reviews.iter().any(|p| yes(p, "required_review_thread_resolution"))
    {
        let open = nodes(pr.pointer("/reviewThreads/nodes")).iter().any(|t| !yes(t, "isResolved"));
        checks.push(Check::new(Rule::Threads, if open { Standing::Unmet } else { Standing::Met }));
    }
    checks.extend(github_builds(pr, &protects, &set("required_status_checks"), builds));
    if state == "BEHIND" {
        checks.push(Check::new(Rule::UpToDate, Standing::Unmet));
    }
    if yes(pr, "isInMergeQueue") {
        checks.push(Check::new(Rule::InLine, Standing::Waiting));
    } else if yes(pr, "isMergeQueueEnabled") {
        checks.push(Check::new(Rule::Queue, Standing::Unmet));
    }

    match state {
        "CLEAN" | "UNSTABLE" | "HAS_HOOKS" => checks
            .iter_mut()
            .filter(|c| !github_refuses_even_when_mergeable(&c.rule))
            .for_each(|c| c.blocks = false),
        _ if checks.iter().any(|c| c.blocks) => {}
        "UNKNOWN" if !checks.iter().any(|c| c.standing == Standing::Unknown) => checks.push(Check::new(
            Rule::Other("GitHub has not worked out yet whether it can merge".into()),
            Standing::Unknown,
        )),
        "DIRTY" => {
            checks.retain(|c| c.rule != Rule::Conflicts);
            checks.push(Check::new(Rule::Conflicts, Standing::Unmet));
        }
        "DRAFT" => checks.push(Check::new(Rule::Draft, Standing::Unmet)),
        "BLOCKED" if checks.iter().any(|c| c.rule == Rule::Builds && c.standing == Standing::Unknown) => {
            checks.iter_mut().filter(|c| c.rule == Rule::Builds).for_each(|c| c.blocks = true)
        }
        "BLOCKED" => {
            checks.push(Check::new(Rule::Other("A rule of this branch blocks it".into()), Standing::Unmet))
        }
        _ => {}
    }

    let allowed = |key: &str, name: &str| {
        yes(repo, key)
            && reviews.iter().all(|p| match p.get("allowed_merge_methods").and_then(Value::as_array) {
                Some(list) => list.iter().any(|m| m.as_str() == Some(name)),
                None => true,
            })
    };
    let linear = yes(&protects, "requiresLinearHistory") || !set("required_linear_history").is_empty();
    let strategies: Vec<MergeStrategy> = [
        (MergeStrategy::Squash, allowed("squashMergeAllowed", "squash")),
        (MergeStrategy::MergeCommit, allowed("mergeCommitAllowed", "merge") && !linear),
        (MergeStrategy::Rebase, allowed("rebaseMergeAllowed", "rebase")),
    ]
    .into_iter()
    .filter_map(|(s, on)| on.then_some(s))
    .collect();
    Some(MergeRules {
        checks,
        strategies: (!strategies.is_empty()).then_some(strategies),
        may_bypass: yes(pr, "viewerCanMergeAsAdmin"),
        auto_merge: None,
        may_edit: pr.get("viewerCanUpdate").and_then(Value::as_bool),
    })
}

const RAN: &str = "/commits/nodes/0/commit/statusCheckRollup/contexts/nodes";

pub fn builds_hidden(data: &Value) -> bool {
    let ran = data.pointer("/repository/pullRequest").and_then(|p| p.pointer(RAN));
    ran.and_then(Value::as_array).is_some_and(|all| all.iter().any(Value::is_null))
}

fn github_refuses_even_when_mergeable(rule: &Rule) -> bool {
    matches!(rule, Rule::Queue | Rule::InLine | Rule::Draft)
}
fn github_builds(pr: &Value, protects: &Value, sets: &[Value], builds: Option<&[Build]>) -> Option<Check> {
    let named = protects.get("requiredStatusCheckContexts").and_then(Value::as_array).into_iter().flatten();
    let in_sets = sets
        .iter()
        .filter_map(|p| p.get("required_status_checks").and_then(Value::as_array))
        .flatten()
        .filter_map(|c| c.get("context"));
    let asked: Vec<&str> = named.chain(in_sets).filter_map(Value::as_str).collect();
    let ran: Vec<(String, Standing)> = match builds {
        Some(all) => all
            .iter()
            .filter(|b| asked.contains(&b.name.as_str()))
            .map(|b| {
                let standing = match b.state {
                    BuildState::Passed => Standing::Met,
                    BuildState::Running => Standing::Waiting,
                    _ => Standing::Unmet,
                };
                (b.name.clone(), standing)
            })
            .collect(),
        None => {
            pr.pointer(RAN).and_then(Value::as_array).into_iter().flatten().filter_map(required_run).collect()
        }
    };
    let unseen = match builds {
        Some(_) => {
            asked.iter().filter(|n| !ran.iter().any(|(r, _)| r == *n)).map(|n| n.to_string()).collect()
        }
        None => Vec::new(),
    };
    let with = |want: Standing| ran.iter().filter(move |(_, s)| *s == want).map(|(n, _)| n.clone());
    let failed: Vec<String> = with(Standing::Unmet).collect();
    let mut running: Vec<String> = with(Standing::Waiting).collect();
    for name in asked {
        if builds.is_none() && !ran.iter().any(|(n, _)| n == name) && !running.iter().any(|r| r == name) {
            running.push(name.to_owned());
        }
    }
    if ran.is_empty() && running.is_empty() && unseen.is_empty() {
        return None;
    }
    let (standing, about) = match (failed.is_empty(), running.is_empty()) {
        (false, _) => (Standing::Unmet, failed),
        (true, false) => (Standing::Waiting, running),
        _ if !unseen.is_empty() => (Standing::Unknown, unseen),
        _ => (Standing::Met, Vec::new()),
    };
    Some(Check { about, ..Check::new(Rule::Builds, standing) })
}

fn required_run(c: &Value) -> Option<(String, Standing)> {
    if c.get("isRequired")?.as_bool() != Some(true) {
        return None;
    }
    let text = |k: &str| c.get(k).and_then(Value::as_str);
    let standing = match text("conclusion").or_else(|| text("state")) {
        Some("SUCCESS" | "NEUTRAL" | "SKIPPED") => Standing::Met,
        None | Some("PENDING" | "EXPECTED") => Standing::Waiting,
        Some(_) => Standing::Unmet,
    };
    Some((text("name").or_else(|| text("context"))?.to_owned(), standing))
}

pub fn gitlab_query(approvals: bool) -> String {
    let more = if approvals { " approvalsRequired approvalsLeft" } else { "" };
    format!(
        "query($path:ID!,$iid:String!){{project(fullPath:$path){{mergeRequest(iid:$iid){{detailedMergeStatus state draft diffHeadSha targetBranch autoMergeEnabled userPermissions{{canMerge updateMergeRequest}} mergeabilityChecks{{identifier status}}{more}}}}}}}"
    )
}

pub fn gitlab_may_edit(data: &Value) -> Option<bool> {
    data.pointer("/project/mergeRequest/userPermissions/updateMergeRequest")?.as_bool()
}

pub fn of_gitlab(data: &Value) -> Option<Vec<Check>> {
    let mr = data.pointer("/project/mergeRequest").filter(|m| m.is_object())?;
    let status = mr.get("detailedMergeStatus").and_then(Value::as_str).unwrap_or_default();
    let mut out: Vec<Check> = mr
        .get("mergeabilityChecks")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|c| {
            let id = c.get("identifier")?.as_str()?;
            let standing = match c.get("status")?.as_str()? {
                "SUCCESS" => Standing::Met,
                "CHECKING" => Standing::Waiting,
                "FAILED" if id.eq_ignore_ascii_case("ci_must_pass") && status == "CI_STILL_RUNNING" => {
                    Standing::Waiting
                }
                "FAILED"
                    if id.eq_ignore_ascii_case("conflict")
                        && matches!(status, "UNCHECKED" | "CHECKING" | "PREPARING") =>
                {
                    Standing::Waiting
                }
                "FAILED" => Standing::Unmet,
                "INACTIVE" => return None,
                _ => Standing::Unknown,
            };
            let mut check = Check::new(gitlab_rule(id), standing);
            if standing == Standing::Met && matches!(check.rule, Rule::Other(_)) {
                return None;
            }
            if check.rule == Rule::Approvals
                && let Some(need) = mr.get("approvalsRequired").and_then(Value::as_u64).filter(|n| *n > 0)
                && let Some(left) = mr.get("approvalsLeft").and_then(Value::as_u64)
            {
                check.needs = Some((need, need.saturating_sub(left)));
            }
            Some(check)
        })
        .collect();
    if mr.pointer("/userPermissions/canMerge").and_then(Value::as_bool) == Some(false) {
        out.push(Check::new(Rule::Permission, Standing::Unmet));
    }
    Some(out)
}

/// Which external checks are in the way, from GitLab's list of them. Its one rule does not say whether
/// a check said no or has not answered; the list does.
pub fn name_external(checks: &mut [Check], list: &Value) {
    let with = |status: &str| -> Vec<String> {
        let of = |c: &&Value| c.get("status").and_then(Value::as_str) == Some(status);
        let all = list.as_array().into_iter().flatten();
        all.filter(of).filter_map(|c| c.get("name")?.as_str().map(str::to_owned)).collect()
    };
    let (standing, about) = match (with("failed"), with("pending")) {
        (failed, _) if !failed.is_empty() => (Standing::Unmet, failed),
        (_, pending) if !pending.is_empty() => (Standing::Waiting, pending),
        _ => return,
    };
    for c in checks.iter_mut().filter(|c| c.rule == Rule::External && c.blocks) {
        (c.standing, c.about) = (standing, about.clone());
    }
}

pub fn gitlab_auto_merge(data: &Value, pr: &PullRequest) -> Option<bool> {
    let mr = data.pointer("/project/mergeRequest")?;
    let on = mr.get("autoMergeEnabled")?.as_bool()?;
    let text = |key: &str| mr.get(key).and_then(Value::as_str);
    let read = pr.is_at(text("diffHeadSha"))
        && mr.get("draft") == Some(&Value::Bool(false))
        && text("targetBranch") == Some(&pr.destination_branch);
    (text("state") == Some("opened") && (on || read)).then_some(on)
}

pub fn of_gitlab_status(status: &str) -> Vec<Check> {
    let standing = match status {
        "" | "mergeable" => return Vec::new(),
        "unchecked" => return Vec::new(),
        "checking" | "preparing" | "approvals_syncing" => {
            return vec![Check::new(Rule::Other("GitLab is still checking it".into()), Standing::Waiting)];
        }
        "ci_still_running" => Standing::Waiting,
        _ => Standing::Unmet,
    };
    vec![Check::new(gitlab_rule(status), standing)]
}

fn gitlab_rule(id: &str) -> Rule {
    let id = id.to_ascii_lowercase();
    let other = |w: &str| Rule::Other(w.to_owned());
    match id.as_str() {
        "not_open" => Rule::Open,
        "draft_status" => Rule::Draft,
        "conflict" => Rule::Conflicts,
        "not_approved" => Rule::Approvals,
        "requested_changes" => Rule::NoObjections,
        "ci_must_pass" | "ci_still_running" | "security_policy_pipeline_check" => Rule::Builds,
        "status_checks_must_pass" => Rule::External,
        "discussions_not_resolved" => Rule::Threads,
        "need_rebase" => Rule::UpToDate,
        "commits_status" => other("Its branch needs commits"),
        "merge_request_blocked" => Rule::AnotherFirst,
        "merge_time" => Rule::Hours,
        "jira_association_missing" => other("Its title or description has to name a Jira task"),
        "title_regex" => other("Its title has to follow the project's pattern"),
        "locked_paths" | "locked_lfs_files" => other("It changes files somebody has locked"),
        "security_policy_violations" => other("It breaks a security policy"),
        _ => other(&format!("The project requires {}", id.replace('_', " "))),
    }
}

#[cfg(test)]
mod schedule_tests {
    use super::*;

    fn waiting_for_builds() -> MergeRules {
        MergeRules {
            checks: vec![Check::new(Rule::Builds, Standing::Waiting)],
            strategies: None,
            may_bypass: false,
            auto_merge: Some(false),
            may_edit: None,
        }
    }

    #[test]
    fn only_a_running_required_build_is_waited_for_and_never_a_bypass() {
        assert!(waiting_for_builds().can_schedule());
        assert!(!MergeRules { may_bypass: true, ..waiting_for_builds() }.can_schedule());
        for other in [Rule::Approvals, Rule::Threads, Rule::Other("x".into())] {
            let mut rules = waiting_for_builds();
            rules.checks.push(Check::new(other.clone(), Standing::Waiting));
            assert!(!rules.can_schedule(), "{other:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::{ProviderKind, fake::FakeForge};

    #[test]
    fn missing_approvals_wait_until_a_reviewer_asks_for_changes() {
        let fake = FakeForge::new(ProviderKind::Bitbucket);
        fake.require("approvals=2");
        let id = fake.open_as("bo", "feat", "main");
        let word = || {
            let pr = fake.get_pr(id).unwrap();
            let rules = fake.merge_rules(&pr).unwrap().unwrap();
            let shown = rules.judged(&pr);
            assert_eq!(shown.stops().is_some(), rules.stops().is_some(), "only what is shown changes");
            shown.word()
        };
        assert_eq!(word(), Word::Waiting);
        fake.request_changes(id, "abc").unwrap();
        assert_eq!(word(), Word::Blocked);
        fake.unrequest_changes(id).unwrap();
        assert_eq!(word(), Word::Waiting);
        fake.approve(id, "abc").unwrap();
        fake.require("approvals=1");
        assert_eq!(word(), Word::Ready);
    }

    /// Nobody has to fix anything there, so it is never red.
    #[test]
    fn a_merge_that_is_the_queues_or_anothers_waits_and_says_why() {
        let fake = FakeForge::new(ProviderKind::GitHub);
        let id = fake.open_as("bo", "feat", "main");
        for (rules, says) in [
            ("queue", "Not in the merge queue yet"),
            ("queue=in", "In line to merge"),
            ("norights", "Somebody with the right must merge it"),
        ] {
            fake.require(rules);
            let pr = fake.get_pr(id).unwrap();
            let rules = fake.merge_rules(&pr).unwrap().unwrap();
            let said = (rules.judged(&pr).word(), rules.refusal(), rules.can_schedule());
            assert_eq!(said, (Word::Waiting, Some(says.into()), false));
        }
    }
}
