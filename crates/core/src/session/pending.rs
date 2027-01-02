use anyhow::{Context, Result, ensure};

use super::Session;
use super::load::read_at;
use crate::forge::{
    BaseUnread, Before, Comment, CommentOn, ErrorKind, InlineAnchor, Moved, NewComment, NewReview, PrState,
    ProviderKind, PullRequest, ReadAt, Verdict, post,
};
use crate::git::Git;
use crate::review::drafts::{Draft, Place};
use crate::review::pending::{Library, PendingComments, Receipt};
use crate::review::{
    Scope,
    ahead::{Ahead, LineMap},
    kept_files, typed,
};
use crate::text::plural;
use std::{collections::HashMap, rc::Rc};

#[derive(Debug, Clone)]
pub enum Shown {
    Count(usize),
    Texts(Vec<String>),
}

impl Shown {
    pub fn of<'a>(texts: impl IntoIterator<Item = &'a String>) -> Self {
        Shown::Texts(texts.into_iter().cloned().collect())
    }

    fn is(&self, held: &[NewComment]) -> bool {
        match self {
            Shown::Count(n) => *n == held.len(),
            Shown::Texts(texts) => texts.iter().eq(held.iter().map(|c| &c.body)),
        }
    }

    fn none(&self) -> bool {
        match self {
            Shown::Count(n) => *n == 0,
            Shown::Texts(texts) => texts.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub held: Option<Shown>,
    pub words: Option<String>,
    pub verdict: Option<Verdict>,
    pub read: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    pub comments: usize,
    pub summary: bool,
    pub verdict: Option<Verdict>,
}

impl Sent {
    pub fn says(&self) -> String {
        let sent = match (self.comments, self.summary) {
            (0, false) => None,
            (0, true) => Some("summary sent".to_string()),
            (n, _) => Some(format!("{} sent", comments(n))),
        };
        match (self.verdict, sent) {
            (Some(v), Some(sent)) => format!("{} · {sent}", v.done()),
            (Some(v), None) => v.done().to_string(),
            (None, Some(sent)) => format!("Review sent · {sent}"),
            (None, None) => "Review sent".to_string(),
        }
    }
}

#[derive(Debug)]
pub struct PartSent {
    pub sent: usize,
    pub left: usize,
    pub summary_sent: bool,
    pub summary_left: bool,
    pub verdict_left: Option<Verdict>,
    /// The host gave no answer to the verdict, and may have taken it.
    pub verdict_unsure: bool,
    pub unsure: bool,
    why: anyhow::Error,
}

impl PartSent {
    /// It stopped as the pull request was not as it had been read.
    pub fn moved(&self) -> Option<Moved> {
        self.why.downcast_ref().copied()
    }

    pub fn why(&self) -> String {
        format!("{:#}", self.why)
    }

    pub fn stopped_by(&self) -> &anyhow::Error {
        &self.why
    }

    pub fn says(&self) -> String {
        let total = self.sent + self.left;
        let mut said = Vec::new();
        if self.left > 0 {
            said.push(format!("{} of {} sent.", self.sent, comments(total)));
        } else if total > 0 {
            let summary = if self.summary_sent { " and summary" } else { "" };
            said.push(format!("{}{summary} sent.", comments(total)));
        }
        if self.summary_sent && (total == 0 || self.left > 0) {
            said.push("Summary sent.".to_string());
        }
        if self.summary_left {
            said.push("Summary not sent.".to_string());
        }
        match self.verdict_left {
            Some(_) if self.verdict_unsure => said.push("The verdict may have gone through.".to_string()),
            Some(_) => said.push("Verdict not sent.".to_string()),
            None => {}
        }
        if self.unsure {
            said.push("Couldn’t confirm delivery.".to_string());
        }
        said.join(" ")
    }
}

impl std::fmt::Display for PartSent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.says().trim_end_matches('.'))
    }
}

impl std::error::Error for PartSent {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.why.as_ref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinesChanged(pub usize);

impl std::fmt::Display for LinesChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (n, lines) = (self.0, if self.0 == 1 { "line has" } else { "lines have" });
        write!(f, "nothing was sent: the {lines} changed under {}", comments(n))
    }
}

impl std::error::Error for LinesChanged {}

fn comments(n: usize) -> String {
    format!("{n} comment{}", plural(n))
}

fn on_the_base(c: &NewComment) -> bool {
    c.inline.as_ref().is_some_and(InlineAnchor::is_on_the_base)
}

/// Origin's copy of the branch a change goes into, as it is now.
fn fetch_base(git: &Git, into: &str) -> Result<()> {
    git.fetch_branch("origin", into)
        .map_err(|e| BaseUnread { into: into.to_string(), why: format!("{e:#}") }.into())
}

/// Whether it is still numbered as what is read `now`.
fn stands(c: &NewComment, now: Option<&ReadAt>) -> bool {
    match c.on() {
        Ok(CommentOn::Line { anchor, head: was }) => now.is_some_and(|now| was.still(&anchor, now)),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The lines a box or a draft is on, and what they were numbered on, where that is not what is read `now`.
fn behind<'a>(on: &'a Place, now: &ReadAt) -> Option<(&'a InlineAnchor, &'a ReadAt)> {
    let Place::Lines { anchor, head: Some(read) } = on else { return None };
    (!read.still(anchor, now)).then_some((anchor, read))
}

fn on_no_line(a: &InlineAnchor) -> InlineAnchor {
    InlineAnchor { to: None, from: None, start_to: None, start_from: None, ..a.clone() }
}

/// Carries the lines of pull request `id` to what is read `now`, reading each two commits against each other once.
struct Carry<'a> {
    git: &'a Git,
    id: u64,
    now: &'a ReadAt,
    maps: HashMap<(String, String), Rc<LineMap>>,
}

impl<'a> Carry<'a> {
    fn to(git: &'a Git, id: u64, now: &'a ReadAt) -> Self {
        Self { git, id, now, maps: HashMap::new() }
    }

    fn map(&mut self, from: &str, to: &str) -> Result<Rc<LineMap>> {
        let between = (from.to_string(), to.to_string());
        if let Some(map) = self.maps.get(&between) {
            return Ok(map.clone());
        }
        let map = Rc::new(if from == to { LineMap::default() } else { self.git.line_map(from, to)? });
        self.maps.insert(between, map.clone());
        Ok(map)
    }

    fn moved(&mut self, a: &InlineAnchor, was: &ReadAt) -> Result<InlineAnchor> {
        let now = self.now;
        let (old, new) = was.base.as_ref().zip(now.base.as_ref()).context("no base they share")?;
        let mut base = LineMap::clone(&*self.map(old, new)?);
        if a.is_on_the_base() {
            base = base.of_file(&a.path, &*self.map(old, &was.commit)?, &*self.map(new, &now.commit)?);
        }
        let by = Ahead::moved(LineMap::clone(&*self.map(&was.commit, &now.commit)?), base);
        Ok(by.to_local(a).unwrap_or_else(|| on_no_line(a)))
    }

    /// `a`, numbered on `was`, as it is numbered now: on no line where it is gone. None where git could not say.
    fn line(&mut self, a: &InlineAnchor, was: &ReadAt) -> Option<InlineAnchor> {
        let moved = self.moved(a, was);
        moved
            .inspect_err(|e| tracing::warn!(target: "murdock::ui", "#{}: a comment's lines: {e:#}", self.id))
            .ok()
    }

    fn place(&mut self, on: &Place) -> Option<Place> {
        let (a, was) = behind(on, self.now)?;
        Some(Place::Lines { anchor: self.line(a, was)?, head: Some(self.now.clone()) })
    }
}

impl Session {
    pub(super) fn carry_pending(&self, git: &Git, pr: &PullRequest, host: Option<&str>) -> PendingComments {
        let Ok(lib) = self.pending() else { return PendingComments::default() };
        let scope = Scope::PullRequest(pr.id);
        let batch = lib.load(&scope).ok().flatten().unwrap_or_default();
        let now = host.map(|host| read_at(git, pr, host));
        let Some(now) = now.filter(|now| !batch.comments.iter().all(|c| stands(c, Some(now)))) else {
            return batch;
        };
        let mut carry = Carry::to(git, pr.id, &now);
        let carried = lib.edit(&scope, |batch| {
            for c in batch.comments.iter_mut().filter(|c| !stands(c, Some(&now))) {
                let (Some(a), Some(was)) = (&c.inline, &c.head) else { continue };
                if let Some(a) = carry.line(a, was) {
                    (c.inline, c.head) = (Some(a), Some(now.clone()));
                }
            }
            Ok(())
        });
        match carried {
            Ok(((), after)) => after,
            Err(_) => batch,
        }
    }

    pub(super) fn carry_drafts(&self, git: &Git, pr: &PullRequest, host: Option<&str>) -> Vec<Draft> {
        let Ok(lib) = self.drafts() else { return Vec::new() };
        let scope = Scope::PullRequest(pr.id);
        let drafts = lib.load(&scope).ok().flatten().unwrap_or_default().drafts;
        let now = host.map(|host| read_at(git, pr, host));
        let Some(now) = now.filter(|now| drafts.iter().any(|d| behind(&d.on, now).is_some())) else {
            return drafts;
        };
        let mut carry = Carry::to(git, pr.id, &now);
        let carried: Vec<(Place, Place)> =
            drafts.iter().filter_map(|d| Some((d.on.clone(), carry.place(&d.on)?))).collect();
        let carried = lib.edit(&scope, |all| {
            for d in &mut all.drafts {
                if let Some((_, now)) = carried.iter().find(|(was, _)| *was == d.on) {
                    d.on = now.clone();
                }
            }
        });
        carried.map_or(drafts, |all| all.drafts)
    }

    /// Where those of `places` that somebody is writing on stand `now`, on no line where theirs is gone, each after
    /// what it was. One that git could not say is left out: it is still numbered as it was read.
    pub fn placed_now(&self, id: u64, places: &[Place], now: &ReadAt) -> Vec<(Place, Place)> {
        let Ok(git) = self.review_git() else { return Vec::new() };
        let mut carry = Carry::to(&git, id, now);
        places.iter().filter_map(|on| Some((on.clone(), carry.place(on)?))).collect()
    }

    pub fn pr_now(&self, id: u64) -> Result<PullRequest> {
        self.forge.invalidate_pr(id);
        self.pr_read(id)
    }

    /// Before a write that was pressed on `read`, which was kept from before the host went away: it answers now,
    /// and the pull request is as it was.
    pub fn still_as_read(&self, read: &PullRequest) -> Result<()> {
        let now = self.pr_now(read.id).map_err(|e| match ErrorKind::of(&e) {
            ErrorKind::Network | ErrorKind::Timeout | ErrorKind::Host => {
                tracing::info!(target: "murdock::forge", "#{} not looked at before a write: {e:#}", read.id);
                anyhow::anyhow!("the host does not answer now, so nothing was sent")
            }
            _ => e,
        })?;
        let commit = read.source_commit.is_none() || now.is_at(read.source_commit.as_deref());
        ensure!(
            commit && now.updated_on == read.updated_on,
            "#{} changed since it was read. Look at it again first",
            read.id
        );
        Ok(())
    }

    pub(crate) fn pr_read(&self, id: u64) -> Result<PullRequest> {
        let mut pr = self.forge.get_pr(id)?;
        if pr.source_commit.is_none()
            && pr.state == PrState::Open
            && !pr.is_strangers()
            && let Ok(git) = self.git()
        {
            git.fetch_branch("origin", &pr.source_branch)?;
            pr.source_commit = git.rev_parse(&crate::git::on_origin(&pr.source_branch)).ok();
        }
        Ok(pr)
    }

    pub fn answer(&self, id: u64, verdict: Option<Verdict>, read: Option<&str>) -> Result<()> {
        let pr = crate::forge::unsent(self.pr_now(id))?;
        let head = answerable(&pr, verdict, read)?;
        let Err(e) = self.give(&pr, verdict, &head) else { return Ok(()) };
        if !ErrorKind::refused(&e)
            && let Ok(now) = self.pr_now(id)
            && given(&now) == (verdict == Some(Verdict::Approve), verdict == Some(Verdict::RequestChanges))
        {
            return Ok(());
        }
        Err(e)
    }

    fn give(&self, pr: &PullRequest, verdict: Option<Verdict>, head: &str) -> Result<()> {
        let (f, id, (approved, objected)) = (self.forge.as_ref(), pr.id, given(pr));
        // On GitHub the newest review is the one that counts, and taking one back needs a right of its own.
        let replaces = verdict.is_some() && f.kind() == ProviderKind::GitHub;
        if objected && verdict != Some(Verdict::RequestChanges) && !replaces {
            f.unrequest_changes(id)?;
        }
        if approved && verdict != Some(Verdict::Approve) && !replaces {
            f.unapprove(id)?;
        }
        match verdict {
            Some(Verdict::Approve) if !approved => f.approve(id, head),
            Some(Verdict::RequestChanges) if !objected => f.request_changes(id, head),
            _ => Ok(()),
        }
    }

    pub fn post(&self, id: u64, c: &NewComment, before: Before) -> Result<Comment> {
        let c = NewComment { body: self.with_pictures_up(&c.body, "")?, ..c.clone() };
        self.base_stands(&c)?;
        post::post(self.forge.as_ref(), id, &c, before)
    }

    /// Where a removed line was numbered on the commit its branch still leaves the base at. A base
    /// rewritten under its own name looks the same in the host's answer, so origin is asked. GitLab names
    /// the commit, and compares it itself.
    fn base_stands(&self, c: &NewComment) -> Result<()> {
        let Some(read) = c.head.as_ref().filter(|_| on_the_base(c)) else { return Ok(()) };
        let (Some(into), Some(base)) = (&read.into, &read.base) else { return Ok(()) };
        if self.forge.kind() == ProviderKind::GitLab {
            return Ok(());
        }
        let git = self.review_git()?;
        fetch_base(&git, into)?;
        match git.merge_base(&crate::git::on_origin(into), &read.commit) {
            Ok(now) if now == *base => Ok(()),
            _ => Err(Moved::Base.into()),
        }
    }

    /// `was`: what the comment said as its edit was opened.
    pub fn rewrite(&self, id: u64, comment: u64, was: &str, body: &str) -> Result<Comment> {
        use crate::review::words::{Was, rewrite_comment};
        let body = self.with_pictures_up(body, was)?;
        rewrite_comment(self.forge.as_ref(), id, comment, Was::Read(was), &body)
    }

    /// `text` with each picture that is kept here or written by its path sent up, and its address the host's. What the
    /// host has in `before` already stays where it is no file here.
    pub fn with_pictures_up(&self, text: &str, before: &str) -> Result<String> {
        let mut written = HashMap::new();
        let root = self.git.as_ref().map(Git::root);
        let text = typed::filed(text, before, root, |file, path| {
            let kept = kept_files::description_media(file).and_then(|()| self.own_pictures());
            let href = kept.and_then(|store| kept_files::stage(&store, file));
            let href = href.map_err(|e| kept_files::PictureStayed::written(path, e))?;
            written.insert(href.rsplit('/').next().unwrap_or_default().to_string(), path.to_string());
            Ok(href)
        })?;
        match crate::review::attachments::kept_in(&text).is_empty() {
            true => Ok(text),
            false => {
                let git = self.review_git()?;
                kept_files::send_comment_pictures(&git, self.forge.as_ref(), &text, &written)
            }
        }
    }

    fn carried_now(&self, id: u64, pr: Option<&PullRequest>, lib: &Library) -> Result<PendingComments> {
        let read = || anyhow::Ok(lib.load(&Scope::PullRequest(id))?.unwrap_or_default());
        let mut batch = read()?;
        let git = self.review_git()?;
        if let Some(pr) = pr.filter(|_| batch.comments.iter().any(on_the_base)) {
            fetch_base(&git, &pr.destination_branch)?;
        }
        let mut now = pr.and_then(|pr| Some(read_at(&git, pr, pr.source_commit.as_deref()?)));
        if !batch.comments.iter().all(|c| stands(c, now.as_ref())) {
            let page = self.read_page(id)?;
            now = page.read_at;
            batch = read()?;
        }
        let gone = |c: &&NewComment| c.lost() || !stands(c, now.as_ref());
        match batch.comments.iter().filter(gone).count() {
            0 => Ok(batch),
            n => Err(LinesChanged(n).into()),
        }
    }

    pub fn send_review(&self, id: u64, a: &Answer) -> Result<Sent> {
        let words = a.words.as_deref().map(str::trim).filter(|w| !w.is_empty());
        let verdict = |sent: usize, summary: bool| -> Result<Sent> {
            let done = Sent { comments: sent, summary, verdict: a.verdict };
            let Some(v) = a.verdict else { return Ok(done) };
            self.answer(id, Some(v), a.read.as_deref()).map(|()| done).map_err(|why| {
                match sent > 0 || summary {
                    true => {
                        let verdict_left = Some(v);
                        PartSent {
                            sent,
                            left: 0,
                            summary_sent: summary,
                            summary_left: false,
                            verdict_left,
                            verdict_unsure: ErrorKind::lost(&why),
                            unsure: false,
                            why,
                        }
                        .into()
                    }
                    false => why,
                }
            })
        };
        if a.held.as_ref().is_none_or(Shown::none) && words.is_none() {
            a.verdict.context("there is nothing to send")?;
            return verdict(0, false);
        }
        let (lib, scope) = (self.pending()?, Scope::PullRequest(id));
        let _sending = lib.sending(&scope)?;
        let batch = lib.load(&scope)?.unwrap_or_default();
        let changed = |n: usize| {
            anyhow::anyhow!("your review has changed since it was shown: it has {} now", comments(n))
        };
        if a.held.as_ref().is_some_and(|shown| !shown.is(&batch.comments)) {
            return Err(changed(batch.comments.len()));
        }
        let mut shown = batch.comments.clone();
        let pr = match a.verdict.is_some() || batch.comments.iter().any(|c| !stands(c, None)) {
            true => Some(crate::forge::unsent(self.pr_now(id))?),
            false => None,
        };
        if let (Some(pr), Some(_)) = (&pr, a.verdict) {
            answerable(pr, a.verdict, a.read.as_deref())?;
        }
        let Some(_) = &a.held else {
            let body = words.unwrap_or_default().to_string();
            self.post(id, &NewComment::general(body), Before::Unread)?;
            return verdict(0, true);
        };
        let total = std::cell::Cell::new(0);
        let filed = std::cell::Cell::new(false);
        let said = std::cell::OnceCell::new();
        let stopped = |unsure, why| -> anyhow::Error {
            let b = lib.load(&scope).ok().flatten().unwrap_or_default();
            PartSent {
                sent: match &b.receipt {
                    Some(r) => r.comments.len(),
                    None if b.is_empty() => total.get(),
                    None => 0,
                },
                left: b.comments.len(),
                summary_sent: match &b.receipt {
                    Some(r) => r.summary.is_some(),
                    None => b.is_empty() && filed.get(),
                },
                summary_left: said.get().map_or(words.is_some(), |w| !filed.get() || b.summary.trim() == w),
                verdict_left: a.verdict,
                // GitHub takes it in the one request that sends the words.
                verdict_unsure: unsure && self.forge.kind() == crate::forge::ProviderKind::GitHub,
                unsure,
                why,
            }
            .into()
        };
        let settle = || -> Result<PendingComments> {
            self.forge.invalidate_pr(id);
            let host = self.forge.comments(id)?;
            let settled = lib.edit(&scope, |b| {
                b.settle(self.forge.kind(), &host);
                Ok(())
            })?;
            Ok(settled.1)
        };
        let now = match batch.receipt {
            Some(_) => settle().map_err(|e| stopped(true, e))?,
            None => {
                let known = post::mine(&crate::forge::unsent(self.forge.comments(id))?);
                PendingComments {
                    receipt: Some(Receipt { known, ..Default::default() }),
                    ..Default::default()
                }
            }
        };
        let mut batch = self.carried_now(id, pr.as_ref(), &lib)?;
        let was_shown = |c: &NewComment| {
            let at = shown.iter().position(|s| (&s.body, s.parent) == (&c.body, c.parent));
            at.map(|at| shown.swap_remove(at)).is_some()
        };
        if !batch.comments.iter().all(was_shown) {
            return Err(changed(batch.comments.len()));
        }
        let ups = batch.comments.iter().map(|c| c.body.as_str()).chain(words);
        // All are there before one goes up.
        ups.clone().try_for_each(|was| {
            typed::filed(was, "", self.git.as_ref().map(Git::root), |file, path| {
                let fits = kept_files::description_media(file);
                fits.map(|()| path.into()).map_err(|e| kept_files::PictureStayed::written(path, e).into())
            })
            .map(drop)
        })?;
        let ups = ups.map(|was| anyhow::Ok((was.trim().to_string(), self.with_pictures_up(was, "")?)));
        let ups: std::collections::HashMap<_, _> = ups.collect::<Result<_>>()?;
        let up = |text: &str| ups.get(text.trim()).filter(|now| *now != text).cloned();
        let words = words.map(|w| &**said.get_or_init(|| up(w).unwrap_or_else(|| w.into())));
        let words = words.filter(|w| !now.took(w));
        let before = now.receipt.unwrap_or_default();
        let mut answered = false;
        let mut summary = None;
        if !batch.comments.is_empty() || words.is_some() {
            batch = lib
                .edit(&scope, |b| {
                    if b.comments != batch.comments {
                        return Err(changed(b.comments.len()));
                    }
                    let texts = b.comments.iter_mut().map(|c| &mut c.body).chain([&mut b.summary]);
                    texts.for_each(|t| *t = up(t).unwrap_or_else(|| std::mem::take(t)));
                    b.receipt.get_or_insert_with(|| before.clone());
                    words.iter().for_each(|w| b.say(w));
                    Ok(())
                })?
                .1;
            filed.set(words.is_some());
            summary = words.filter(|w| batch.summary.trim() == *w);
            total.set(before.comments.len() + batch.comments.len());
            let review = NewReview {
                comments: &batch.comments,
                summary,
                verdict: a.verdict.zip(pr.as_ref().and_then(|p| p.source_commit.as_deref())),
            };
            let sent = self.forge.submit_review(id, &review, &mut |what| {
                answered |= matches!(what, crate::forge::Landed::Verdict);
                lib.edit(&scope, |b| {
                    b.landed(what);
                    Ok(())
                })?;
                Ok(())
            });
            if let Err(e) = sent {
                let refused = ErrorKind::refused(&e);
                let now = if refused { None } else { settle().ok() };
                if !now.as_ref().is_some_and(PendingComments::is_empty) {
                    return Err(stopped(now.is_none() && !refused, e));
                }
            }
        }
        lib.edit(&scope, |b| {
            b.receipt = None;
            Ok(())
        })?;
        let sent = before.comments.len().max(total.get());
        let summary = summary.is_some() || before.summary.is_some();
        match answered {
            true => Ok(Sent { comments: sent, summary, verdict: a.verdict }),
            false => verdict(sent, summary),
        }
    }
}

fn given(pr: &PullRequest) -> (bool, bool) {
    pr.reviewers.iter().find(|r| r.is_me).map_or((false, false), |r| (r.approved, r.changes_requested))
}

fn answerable(pr: &PullRequest, verdict: Option<Verdict>, read: Option<&str>) -> Result<String> {
    let head = pr.source_commit.clone().unwrap_or_default();
    if verdict.is_some() {
        if pr.state != PrState::Open {
            return Err(Moved::Closed.into());
        }
        if head.is_empty() || !pr.is_at(read) {
            return Err(Moved::Commits.into());
        }
    }
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_before_it_stopped_is_all_said() {
        let part = |sent, left, summary_sent, summary_left| {
            let verdict_left = Some(Verdict::Approve);
            let (verdict_unsure, why) = (false, anyhow::anyhow!("no"));
            PartSent {
                sent,
                left,
                summary_sent,
                summary_left,
                verdict_left,
                verdict_unsure,
                unsure: false,
                why,
            }
        };
        let says =
            |sent, left, summary_sent, summary_left| part(sent, left, summary_sent, summary_left).says();
        assert_eq!(says(2, 0, true, false), "2 comments and summary sent. Verdict not sent.");
        assert_eq!(says(1, 0, false, false), "1 comment sent. Verdict not sent.");
        assert_eq!(says(0, 0, true, false), "Summary sent. Verdict not sent.");
        let lost = PartSent { verdict_unsure: true, ..part(0, 0, true, false) }.says();
        assert_eq!(lost, "Summary sent. The verdict may have gone through.");
        assert_eq!(says(1, 2, false, true), "1 of 3 comments sent. Summary not sent. Verdict not sent.");
    }
}
