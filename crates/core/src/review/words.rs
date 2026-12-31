//! A new title or description of an open pull request that waits here for the push of the commits it is about.
//!
//! The rule, for whoever writes one: it waits while the branch has commits that are not pushed, else it goes at once.
//! A push from here takes it along. It never goes over a text on the host that is not the one it was written on:
//! then both stay as they are, and a person picks. On somebody else's branch only commits on top of theirs wait to be
//! pushed: an older copy of it here is no work.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::Scope;
use super::ahead::Ahead;
use super::kept_files::{self, SentFile, Takes};
use super::library::Document;
use super::private::Private;
use crate::forge::{
    Comment, Forge, PrState, PullRequest, charts,
    rules::{self, MergeRules},
};
use crate::git::Git;
use crate::progress;
use crate::stack::{PrField, plan::title};

type Library = super::library::Library<Words>;

pub const BOTH: [PrField; 2] = [PrField::Title, PrField::Description];

/// What waits for one pull request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    /// The branch its commits are on.
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Held>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Held>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub text: String,
    /// What the host had when it was written: only over this does it go.
    pub was: String,
}

impl Words {
    fn of(&self, field: PrField) -> Option<&Held> {
        match field {
            PrField::Title => self.title.as_ref(),
            PrField::Description => self.description.as_ref(),
        }
    }

    fn slot(&mut self, field: PrField) -> &mut Option<Held> {
        match field {
            PrField::Title => &mut self.title,
            PrField::Description => &mut self.description,
        }
    }
}

impl Document for Words {
    const DIR: &'static str = "waiting-text";
    fn parse(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }
    fn is_empty(&self) -> bool {
        self.title.is_none() && self.description.is_none()
    }
}

impl Private for Words {
    fn join(&mut self, older: Self) {
        self.title = self.title.take().or(older.title);
        self.description = self.description.take().or(older.description);
        if self.branch.is_empty() {
            self.branch = older.branch;
        }
    }
    /// Its pictures are the branch's artifacts and stay in their store.
    fn texts(&mut self) -> Vec<&mut String> {
        Vec::new()
    }
}

/// Hosts change line ends and the space around a text.
pub fn same(a: &str, b: &str) -> bool {
    let plain = |t: &str| t.replace("\r\n", "\n").trim().to_string();
    a == b || plain(a) == plain(b)
}

pub fn on_host(pr: &PullRequest, field: PrField) -> &str {
    match field {
        PrField::Title => &pr.title,
        PrField::Description => pr.written(),
    }
}

/// One text that waits, beside what reviewers see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Waits {
    pub text: String,
    pub host: String,
    /// Somebody changed it on the host after this was written, so it goes nowhere until a person picks.
    pub changed: bool,
}

/// What waits for a pull request, as its page, the command line and the phone say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unsent {
    pub id: u64,
    pub title: Option<Waits>,
    pub description: Option<Waits>,
    /// There are commits to push, which take it along.
    pub pushes: bool,
    pub open: bool,
}

impl Unsent {
    pub fn of(&self, field: PrField) -> Option<&Waits> {
        match field {
            PrField::Title => self.title.as_ref(),
            PrField::Description => self.description.as_ref(),
        }
    }

    fn named(&self, changed: bool) -> Vec<&'static str> {
        BOTH.into_iter()
            .filter(|f| self.of(*f).is_some_and(|w| w.changed == changed))
            .map(PrField::label)
            .collect()
    }

    /// What waits once `text` waits for `field`, or once the host has what waited (`None`).
    pub fn after(
        was: Option<&Unsent>,
        pr: &PullRequest,
        field: PrField,
        text: Option<&str>,
    ) -> Option<Unsent> {
        let none = || Unsent { id: pr.id, title: None, description: None, pushes: true, open: true };
        let mut now = was.cloned().unwrap_or_else(none);
        let slot = match field {
            PrField::Title => &mut now.title,
            PrField::Description => &mut now.description,
        };
        let (host, changed) = (on_host(pr, field), slot.as_ref().is_some_and(|w| w.changed));
        let waits = |text: &str| Waits { text: text.into(), host: host.into(), changed };
        *slot = text.filter(|t| !same(t, host)).map(waits);
        (now.title.is_some() || now.description.is_some()).then_some(now)
    }

    /// The text that stands here, which the next one is written on.
    pub fn stands<'a>(&'a self, pr: &'a PullRequest, field: PrField) -> &'a str {
        self.of(field).map_or_else(|| on_host(pr, field), |w| &w.text)
    }

    /// What a push takes along, "description" or "title and description". `None`: nothing.
    pub fn goes(&self) -> Option<String> {
        let goes = self.named(false);
        (self.open && !goes.is_empty()).then(|| goes.join(" and "))
    }

    /// The step of a plan that sends it.
    pub(crate) fn step(&self) -> Option<String> {
        Some(title::words(self.id, &self.goes()?))
    }

    /// What a plan says of a text that does not go, as a person has to pick first.
    pub(crate) fn stays(&self) -> Option<String> {
        self.changed().then(|| format!("#{}: {}", self.id, self.says()))
    }

    /// Whether a person has to pick between two texts.
    pub fn changed(&self) -> bool {
        !self.named(true).is_empty()
    }

    /// What a person has to pick between, or all that waits where nobody has to.
    pub fn asks(&self) -> Vec<(PrField, &Waits)> {
        let all = BOTH.into_iter().filter_map(|f| Some((f, self.of(f)?)));
        all.filter(|(_, w)| w.changed == self.changed()).collect()
    }

    /// All that waits, by name.
    pub fn what(&self) -> String {
        let all: Vec<&str> = BOTH.into_iter().filter(|f| self.of(*f).is_some()).map(PrField::label).collect();
        all.join(" and ")
    }

    pub fn says(&self) -> String {
        let one = |names: &[&str]| names.len() == 1;
        if !self.open {
            let were = if self.what().contains(" and ") { "were" } else { "was" };
            return format!("#{} is closed. Your new {} {were} never sent.", self.id, self.what());
        }
        let (goes, changed) = (self.named(false), self.named(true));
        let mut out = Vec::new();
        if !changed.is_empty() {
            let stay = if one(&changed) { "stays" } else { "stay" };
            out.push(format!(
                "Somebody changed the {} after you wrote yours. Yours {stay} here.",
                changed.join(" and ")
            ));
        }
        if !goes.is_empty() {
            let (them, go) = if one(&goes) { ("It", "goes") } else { ("They", "go") };
            out.push(format!("Reviewers don’t see this {} yet.", goes.join(" and ")));
            out.push(match self.pushes {
                true => format!("{them} {go} out when you push."),
                false => "The commits are pushed already.".into(),
            });
        }
        out.join(" ")
    }
}

/// Whether the title and the description of `pr` open for writing, whoever opened it. A host that has not said lets
/// me try, and decides as it is written.
pub fn editable(pr: &PullRequest, rules: Option<&MergeRules>) -> bool {
    pr.state == PrState::Open && rules.and_then(|r| r.may_edit) != Some(false)
}

/// Stops where the host is known not to let me change the words of `pr`: before a file goes up, which nothing takes back.
pub(super) fn allowed(forge: &dyn Forge, pr: &PullRequest, what: &str) -> Result<()> {
    if pr.author_is_me || pr.state != PrState::Open || editable(pr, rules::read(forge, pr).as_ref()) {
        return Ok(());
    }
    bail!(
        "{} does not let you change the {what} of #{}, which {} opened",
        forge.kind().label(),
        pr.id,
        pr.author
    )
}

/// Whether new words of `pr` wait for the push of commits here, which stand `on_top` of the host's or beside them.
fn waits(pr: &PullRequest, unpushed: bool, on_top: impl FnOnce() -> bool) -> bool {
    pr.state == PrState::Open && unpushed && (pr.author_is_me || on_top())
}

pub fn waits_for(pr: &PullRequest, ahead: Option<&Ahead>) -> bool {
    waits(pr, ahead.is_some(), || ahead.is_some_and(|a| !a.rewritten))
}

fn waits_for_push(git: &Git, pr: &PullRequest) -> bool {
    waits(pr, crate::session::has_unpushed(git, pr), || crate::session::is_on_top(git, pr))
}

fn library(git: &Git, forge: &dyn Forge) -> Result<Library> {
    let dir = git.git_common_dir();
    let owner = forge.owner();
    let owner = owner.clone().settled(dir).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::library", "waiting text not carried over: {e:#}");
        owner
    });
    Ok(Library::of(dir, &owner))
}

/// What waits for `pr`, beside what the host has in it. Reads git and a file, never the host.
pub fn unsent(git: &Git, forge: &dyn Forge, pr: &PullRequest) -> Result<Option<Unsent>> {
    let Some(held) = library(git, forge)?.load(&Scope::PullRequest(pr.id))? else { return Ok(None) };
    let waits = |field| {
        let h: &Held = held.of(field)?;
        let host = on_host(pr, field);
        // Sent by somebody's hand, or by a push whose answer was lost.
        (!same(&h.text, host)).then(|| Waits {
            text: h.text.clone(),
            host: host.to_string(),
            changed: !same(&h.was, host),
        })
    };
    let (title, description) = (waits(PrField::Title), waits(PrField::Description));
    if title.is_none() && description.is_none() {
        return Ok(None);
    }
    let open = pr.state == PrState::Open;
    let pushes = waits_for_push(git, pr);
    Ok(Some(Unsent { id: pr.id, title, description, pushes, open }))
}

/// The same, where not being able to read it is no reason to stop.
pub fn unsent_or_none(git: &Git, forge: &dyn Forge, pr: &PullRequest) -> Option<Unsent> {
    unsent(git, forge, pr).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::library", "#{}: the text that waits was not read: {e:#}", pr.id);
        None
    })
}

/// One line of two texts beside each other: what the host has, what is new, and which words of each the other lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beside {
    pub host: Option<String>,
    pub mine: Option<String>,
    pub host_marks: Vec<std::ops::Range<usize>>,
    pub mine_marks: Vec<std::ops::Range<usize>>,
}

impl Beside {
    pub fn differs(&self) -> bool {
        self.host != self.mine
    }
}

impl Waits {
    /// Both, line for line. A changed line stands beside the one it was, where there is one.
    pub fn beside(&self) -> Vec<Beside> {
        let lines = |t: &str| t.trim_end().lines().map(str::to_string).collect::<Vec<_>>();
        let (host, mine) = (lines(&self.host), lines(&self.text));
        let (mut out, mut h, mut m) = (Vec::new(), 0, 0);
        let end = (host.len()..host.len(), mine.len());
        for (run, at) in crate::text::shared(&host, &mine).into_iter().chain([end]) {
            for i in 0..(run.start - h).max(at - m) {
                let one = |of: &[String], from: usize, to: usize| of[from..to].get(i).cloned();
                let (was, new) = (one(&host, h, run.start), one(&mine, m, at));
                let (host_marks, mine_marks) = match (&was, &new) {
                    (Some(was), Some(new)) => super::word_changes(was, new),
                    _ => Default::default(),
                };
                out.push(Beside { host: was, mine: new, host_marks, mine_marks });
            }
            out.extend(run.clone().map(|i| Beside {
                host: Some(host[i].clone()),
                mine: Some(host[i].clone()),
                host_marks: Vec::new(),
                mine_marks: Vec::new(),
            }));
            (h, m) = (run.end, at + run.len());
        }
        out
    }
}

/// When a text was last written or taken off here, for an open window to notice.
pub fn moved(common_dir: &Path) -> Option<std::time::SystemTime> {
    let owners = std::fs::read_dir(crate::brand::repo_dir(common_dir).join(Words::DIR)).ok()?;
    owners.flatten().filter_map(|owner| owner.metadata().ok()?.modified().ok()).max()
}

/// What waits for `branch`, for a plan to notice that it changed since it was shown.
pub fn mark(git: &Git, branch: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    let dir = crate::brand::repo_dir(git.git_common_dir()).join(Words::DIR);
    let mut found: Vec<String> = Vec::new();
    for owner in std::fs::read_dir(dir).ok()?.flatten() {
        for file in std::fs::read_dir(owner.path()).into_iter().flatten().flatten() {
            let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
            if Words::parse(&text).is_ok_and(|w| w.branch == branch) {
                found.push(text);
            }
        }
    }
    found.sort();
    (!found.is_empty()).then(|| crate::text::hex(&Sha256::digest(found.join("\n").as_bytes())[..8]))
}

/// `id` as the host has it now, with its diagrams in it.
pub(crate) fn now(forge: &dyn Forge, id: u64) -> Result<PullRequest> {
    forge.invalidate_pr(id);
    let mut pr = crate::forge::unsent(forge.get_pr(id))?;
    charts::read_pr(forge, &mut pr);
    Ok(pr)
}

/// One text somebody wrote.
pub struct Edit<'a> {
    pub field: PrField,
    pub text: &'a str,
    /// What they had in front of them as they wrote it, with what of it may still be on its way. Empty: what stands now.
    pub read: &'a [&'a str],
    /// It is not to wait.
    pub now: bool,
    /// Where a picture it names by a relative path is.
    pub cwd: &'a Path,
}

/// Somebody else wrote another here since the one that was read.
#[derive(Debug)]
pub struct WrittenSince(PrField);

impl std::fmt::Display for WrittenSince {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "another new {} was saved here since you opened this one; look at it first", self.0.label())
    }
}

impl std::error::Error for WrittenSince {}

pub enum Wrote {
    Sent {
        pr: Box<PullRequest>,
        files: Vec<SentFile>,
    },
    Waits(Unsent),
    /// It is what the host has.
    Same(Box<PullRequest>),
}

impl Wrote {
    pub fn says(&self, id: u64, field: PrField) -> String {
        let field = field.label();
        match self {
            Wrote::Sent { files, .. } => {
                let new: Vec<&str> = files.iter().filter(|f| f.new).map(|f| f.name.as_str()).collect();
                let sent = match new.as_slice() {
                    [] => String::new(),
                    names => format!("; sent to the host: {}", names.join(", ")),
                };
                format!("#{id}: {field} saved{sent}")
            }
            Wrote::Same(_) => format!("#{id}: {field} saved"),
            Wrote::Waits(u) if u.changed() => format!("#{id}: {field} saved here. {}", u.says()),
            Wrote::Waits(_) => format!("#{id}: {field} saved here. It goes out when you push"),
        }
    }
}

/// The one way a title or a description of a pull request is written.
pub fn write(
    git: &Git,
    forge: &dyn Forge,
    id: u64,
    edit: &Edit,
    on_sent: &mut dyn FnMut(&SentFile),
) -> Result<Wrote> {
    let field = edit.field;
    let (lib, scope) = (library(git, forge)?, Scope::PullRequest(id));
    let pr = now(forge, id)?;
    allowed(forge, &pr, field.label())?;
    let host = on_host(&pr, field).to_string();
    let held = lib.load(&scope)?.and_then(|w| w.of(field).cloned());
    // One that reached the host already waits no more, whoever took it there.
    let waits = held.as_ref().filter(|h| !same(&h.text, &host));
    let stands = waits.map_or(host.as_str(), |h| h.text.as_str());
    let has_read = |text: &str| edit.read.is_empty() || edit.read.iter().any(|r| same(r, text));
    if waits.is_some_and(|h| !has_read(&h.text)) {
        return Err(WrittenSince(field).into());
    }
    let text = match field {
        PrField::Title if edit.text.trim().is_empty() => bail!("a title cannot be empty"),
        PrField::Title => edit.text.trim().to_string(),
        PrField::Description => {
            let takes = Takes { cwd: edit.cwd, before: Some(stands) };
            kept_files::take_in(git, &pr.source_branch, edit.text.trim(), &takes)?
        }
    };
    let was = match waits {
        Some(h) => h.was.clone(),
        None if has_read(&host) => host.clone(),
        None => edit.read[0].to_string(),
    };
    let keep = |words: Option<Held>| {
        lib.change(&scope, |w: &mut Words| {
            if w.of(field) != held.as_ref() {
                return Err(WrittenSince(field).into());
            }
            w.branch = pr.source_branch.clone();
            *w.slot(field) = words;
            Ok(())
        })
    };
    if same(&text, &host) {
        keep(None)?;
        return Ok(Wrote::Same(Box::new(pr)));
    }
    let changed = !same(&was, &host);
    if changed || (!edit.now && waits_for_push(git, &pr)) {
        keep(Some(Held { text, was }))?;
        let unsent = unsent(git, forge, &pr)?.context("it was just kept")?;
        return Ok(Wrote::Waits(unsent));
    }
    let (pr, files) = put(git, forge, &pr, &[(field, text)], on_sent)?;
    if held.is_some() {
        went(&lib, &pr, &[(field, held)])?;
    }
    Ok(Wrote::Sent { pr: Box::new(pr), files })
}

fn put(
    git: &Git,
    forge: &dyn Forge,
    pr: &PullRequest,
    texts: &[(PrField, String)],
    on_sent: &mut dyn FnMut(&SentFile),
) -> Result<(PullRequest, Vec<SentFile>)> {
    let of = |field| texts.iter().find(|(f, _)| *f == field).map(|(_, t)| t.as_str());
    let title = of(PrField::Title);
    let Some(description) = of(PrField::Description) else {
        return Ok((forge.update_pr_text(pr.id, title, None)?, Vec::new()));
    };
    let takes = Takes { cwd: git.root(), before: Some(pr.written()) };
    let mut out = None;
    let sent = kept_files::put_description(
        git,
        forge,
        &pr.source_branch,
        pr.id,
        &takes,
        description,
        on_sent,
        |t| {
            out = Some(forge.update_pr_text(pr.id, title, Some(t))?);
            Ok(())
        },
    )?;
    Ok((out.context("the description was not written")?, sent.files))
}

/// A comment has other words on the host than the ones its edit was written on, or nobody read those here.
#[derive(Debug)]
pub struct CommentChanged {
    /// What it says now. Whoever was told may write over it.
    pub now: String,
    was_read: bool,
}

impl std::fmt::Display for CommentChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.was_read {
            true => write!(
                f,
                "this comment was changed on the host since you read it. It now says:\n{}",
                self.now
            ),
            false => write!(f, "this comment was not read here yet. It says:\n{}", self.now),
        }
    }
}

impl std::error::Error for CommentChanged {}

/// What a comment said to whoever edits it.
#[derive(Debug, Clone, Copy)]
pub enum Was<'a> {
    Read(&'a str),
    /// Nobody read it here: nothing is written, and [`CommentChanged`] has what it says.
    Unread,
}

/// Writes `body` over my comment, which said `was`. Words nobody saw stay.
pub fn rewrite_comment(forge: &dyn Forge, pr: u64, comment: u64, was: Was, body: &str) -> Result<Comment> {
    forge.invalidate_pr(pr);
    let now = forge.comments(pr)?.into_iter().find(|c| c.id == comment && !c.deleted);
    rewrite_read(forge, pr, now.with_context(|| format!("#{pr} has no comment {comment}"))?, was, body)
}

/// The same on `now`, which was read for this.
pub fn rewrite_read(forge: &dyn Forge, pr: u64, mut now: Comment, was: Was, body: &str) -> Result<Comment> {
    let is = |said: &str| matches!(was, Was::Read(was) if same(was, said));
    // The line that names its artifact is not shown everywhere, and stays.
    let said = crate::forge::artifacts::without_marker(&now).filter(|said| is(said));
    let whole = said.map(|said| format!("{}{}", body.trim_end(), &now.body[said.len()..]));
    if whole.is_none() && !is(&now.body) {
        // The page shows a chart as what it was drawn from.
        charts::read_in(forge, pr, std::slice::from_mut(&mut now));
    }
    let body = whole.as_deref().unwrap_or(body);
    // A save whose answer was lost.
    if same(body, &now.body) {
        return Ok(now);
    }
    if whole.is_none() && !is(&now.body) {
        return Err(CommentChanged { now: now.body, was_read: matches!(was, Was::Read(_)) }.into());
    }
    forge.update_comment(pr, now.id, body)
}

/// What a command last printed of a pull request: the next one that writes it was written on that.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Printed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// My comments.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    comments: BTreeMap<u64, String>,
}

impl Printed {
    fn slot(&mut self, field: PrField) -> &mut Option<String> {
        match field {
            PrField::Title => &mut self.title,
            PrField::Description => &mut self.description,
        }
    }
}

impl Document for Printed {
    const DIR: &'static str = "printed-text";
    fn parse(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }
    fn is_empty(&self) -> bool {
        self.title.is_none() && self.description.is_none() && self.comments.is_empty()
    }
}

impl Private for Printed {
    fn join(&mut self, older: Self) {
        self.title = self.title.take().or(older.title);
        self.description = self.description.take().or(older.description);
        older.comments.into_iter().for_each(|(id, text)| {
            self.comments.entry(id).or_insert(text);
        });
    }
    fn texts(&mut self) -> Vec<&mut String> {
        Vec::new()
    }
}

fn printed_in(git: &Git, forge: &dyn Forge) -> super::library::Library<Printed> {
    super::library::Library::of(git.git_common_dir(), &forge.owner())
}

/// Notes that a command printed `text`, or wrote it.
pub fn printed(git: &Git, forge: &dyn Forge, id: u64, field: PrField, text: &str) -> Result<()> {
    printed_in(git, forge).change(&Scope::PullRequest(id), |p| {
        *p.slot(field) = Some(text.to_string());
        Ok(())
    })?;
    Ok(())
}

pub fn last_printed(git: &Git, forge: &dyn Forge, id: u64, field: PrField) -> Result<Option<String>> {
    Ok(printed_in(git, forge).load(&Scope::PullRequest(id))?.and_then(|mut p| p.slot(field).take()))
}

/// Notes the comments of mine among `all`, which a command printed or wrote.
pub fn printed_comments<'a>(
    git: &Git,
    forge: &dyn Forge,
    id: u64,
    all: impl IntoIterator<Item = &'a Comment>,
) -> Result<()> {
    let mine = all.into_iter().filter(|c| c.author_is_me && !c.deleted && !c.pending);
    let mine: Vec<(u64, String)> = mine.map(|c| (c.id, c.body.clone())).collect();
    if !mine.is_empty() {
        printed_in(git, forge).change(&Scope::PullRequest(id), |p| {
            p.comments.extend(mine.iter().cloned());
            Ok(())
        })?;
    }
    Ok(())
}

pub fn last_printed_comment(git: &Git, forge: &dyn Forge, id: u64, comment: u64) -> Result<Option<String>> {
    let printed = printed_in(git, forge).load(&Scope::PullRequest(id))?;
    Ok(printed.and_then(|mut p| p.comments.remove(&comment)))
}

/// Pictures get another address as a text goes: what was printed of it is what the host has now.
fn printed_went(git: &Git, forge: &dyn Forge, pr: &PullRequest, sent: &[(PrField, Option<Held>)]) {
    let noted = printed_in(git, forge).change(&Scope::PullRequest(pr.id), |p| {
        for (field, sent) in sent {
            let slot = p.slot(*field);
            if slot.as_deref().is_some_and(|was| sent.as_ref().is_some_and(|h| same(&h.text, was))) {
                *slot = Some(on_host(pr, *field).to_string());
            }
        }
        Ok(())
    });
    if let Err(e) = noted {
        tracing::warn!(target: "murdock::library", "#{}: what was printed is not noted: {e:#}", pr.id);
    }
}

/// Takes off what went. What was written here meanwhile waits on, and was written on what went.
fn went(lib: &Library, pr: &PullRequest, sent: &[(PrField, Option<Held>)]) -> Result<()> {
    lib.change(&Scope::PullRequest(pr.id), |w: &mut Words| {
        for (field, sent) in sent {
            let slot = w.slot(*field);
            if slot == sent {
                *slot = None;
            } else if let Some(newer) = slot {
                newer.was = on_host(pr, *field).to_string();
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// What became of the text that waited.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Went {
    pub id: u64,
    pub sent: Vec<PrField>,
    /// What stays here, a sentence each.
    pub stays: Vec<String>,
}

impl Went {
    /// "description" or "title and description". `None`: nothing went.
    pub fn what(&self) -> Option<String> {
        let names: Vec<&str> = self.sent.iter().map(|f| f.label()).collect();
        (!names.is_empty()).then(|| names.join(" and "))
    }

    pub fn lines(&self) -> Vec<String> {
        let sent = self.what().map(|what| format!("#{}: reviewers see the new {what}", self.id));
        sent.into_iter().chain(self.stays.iter().cloned()).collect()
    }
}

/// Sends what waits for `id`. `None`: nothing does. What somebody changed on the host stays here.
pub fn send(git: &Git, forge: &dyn Forge, id: u64) -> Result<Option<Went>> {
    let lib = library(git, forge)?;
    let Some(held) = lib.load(&Scope::PullRequest(id))? else { return Ok(None) };
    let pr = now(forge, id)?;
    refuse_closed(&pr)?;
    let mut out = Went { id, ..Went::default() };
    let (mut go, mut done) = (Vec::new(), Vec::new());
    for field in BOTH {
        let Some(h) = held.of(field) else { continue };
        let host = on_host(&pr, field);
        if same(&h.text, host) {
            done.push((field, Some(h.clone())));
        } else if same(&h.was, host) {
            go.push((field, h.text.clone()));
        } else {
            out.stays.push(format!(
                "#{id}: the new {what} stays here, as somebody changed the {what} on the host after it was written. \
                 See both with `{cli} pr {id} waiting`",
                what = field.label(),
                cli = crate::brand::CLI,
            ));
        }
    }
    went(&lib, &pr, &done)?;
    if go.is_empty() {
        return Ok((!out.stays.is_empty()).then_some(out));
    }
    allowed(forge, &pr, &go.iter().map(|(f, _)| f.label()).collect::<Vec<_>>().join(" and "))?;
    let (after, _) = put(git, forge, &pr, &go, &mut |_| {})?;
    out.sent = go.iter().map(|(f, _)| *f).collect();
    let sent: Vec<_> = out.sent.iter().map(|f| (*f, held.of(*f).cloned())).collect();
    went(&lib, &after, &sent)?;
    printed_went(git, forge, &after, &sent);
    Ok(Some(out))
}

fn refuse_closed(pr: &PullRequest) -> Result<()> {
    anyhow::ensure!(
        pr.state == PrState::Open,
        "#{} is closed, so the text that waits here was not sent",
        pr.id
    );
    Ok(())
}

/// What waits for `id`, for a plan. Asks the host only where something does.
pub fn planned(git: &Git, forge: &dyn Forge, id: u64) -> Result<Option<Unsent>> {
    if library(git, forge)?.load(&Scope::PullRequest(id))?.is_none() {
        return Ok(None);
    }
    // Read whole: a listed one may come without its description as it was written.
    let mut pr = forge.get_pr(id)?;
    charts::read_pr(forge, &mut pr);
    unsent(git, forge, &pr)
}

pub(crate) fn planned_all(
    git: &Git,
    forge: &dyn Forge,
    prs: impl IntoIterator<Item = u64>,
) -> Result<Vec<Unsent>> {
    prs.into_iter().filter_map(|id| planned(git, forge, id).transpose()).collect()
}

/// The same after a push, which stands whatever becomes of the text.
pub(crate) fn send_along(git: &Git, forge: &dyn Forge, id: u64) -> Option<Went> {
    let goes = planned(git, forge, id).ok().flatten().and_then(|u| u.goes());
    let sent = match goes {
        Some(what) => progress::run(title::words(id, &what), || send(git, forge, id)),
        None => send(git, forge, id),
    };
    match sent {
        Ok(went) => went,
        Err(e) => {
            let why = format!("#{id}: the new text did not go out and waits here: {e:#}");
            Some(Went { id, sent: Vec::new(), stays: vec![why] })
        }
    }
}

/// Which text a person was shown, for what throws one of the two away.
pub struct Seen<'a> {
    pub field: PrField,
    pub mine: &'a str,
    pub host: &'a str,
}

fn still(w: &Words, seen: &Seen) -> Result<()> {
    match w.of(seen.field).is_some_and(|h| same(&h.text, seen.mine)) {
        true => Ok(()),
        false => Err(WrittenSince(seen.field).into()),
    }
}

/// Throws away what waits, as it was shown. What the host has stays.
pub fn discard(git: &Git, forge: &dyn Forge, id: u64, seen: &[Seen]) -> Result<()> {
    library(git, forge)?.change(&Scope::PullRequest(id), |w: &mut Words| {
        seen.iter().try_for_each(|s| still(w, s))?;
        seen.iter().for_each(|s| *w.slot(s.field) = None);
        Ok(())
    })?;
    Ok(())
}

/// Mine is to go over what the host has, as both were shown: at once where there is nothing to push, else with it.
pub fn use_mine(git: &Git, forge: &dyn Forge, pr: &PullRequest, seen: &[Seen]) -> Result<Option<Went>> {
    refuse_closed(pr)?;
    library(git, forge)?.change(&Scope::PullRequest(pr.id), |w: &mut Words| {
        seen.iter().try_for_each(|s| still(w, s))?;
        for s in seen {
            if let Some(h) = w.slot(s.field) {
                h.was = s.host.to_string();
            }
        }
        Ok(())
    })?;
    if waits_for_push(git, pr) { Ok(None) } else { send(git, forge, pr.id) }
}

/// Puts `lines` at the end of the description that waits, or that is to: whether it did. False: it goes at once.
pub(super) fn add_lines(
    git: &Git,
    forge: &dyn Forge,
    id: u64,
    lines: impl FnOnce() -> Vec<String>,
) -> Result<bool> {
    let lib = library(git, forge)?;
    let pr = now(forge, id)?;
    let went = |h: &Held| same(&h.text, pr.written());
    let waits = lib.load(&Scope::PullRequest(id))?.and_then(|w| w.description).is_some_and(|h| !went(&h));
    if pr.state != PrState::Open || !(waits || waits_for_push(git, &pr)) {
        return Ok(false);
    }
    let lines = lines();
    if lines.is_empty() {
        return Ok(true);
    }
    lib.change(&Scope::PullRequest(id), |w: &mut Words| {
        w.description.take_if(|h| went(h));
        w.branch = pr.source_branch.clone();
        let host = || pr.written().to_string();
        let held = w.description.get_or_insert_with(|| Held { text: host(), was: host() });
        let before = held.text.trim_end();
        let gap = if before.is_empty() { "" } else { "\n\n" };
        held.text = format!("{before}{gap}{}", lines.join("\n\n"));
        Ok(())
    })?;
    Ok(true)
}

/// What waited for `from` waits for `to`, which was opened in its place with the same text, from `branch`.
pub(crate) fn carry(git: &Git, forge: &dyn Forge, from: u64, (to, branch): (u64, &str)) -> Result<()> {
    let lib = library(git, forge)?;
    let Some(words) = lib.load(&Scope::PullRequest(from))? else { return Ok(()) };
    lib.change(&Scope::PullRequest(to), |w: &mut Words| {
        *w = Words { branch: branch.to_string(), ..words };
        Ok(())
    })?;
    lib.change(&Scope::PullRequest(from), |w: &mut Words| {
        *w = Words::default();
        Ok(())
    })?;
    Ok(())
}
