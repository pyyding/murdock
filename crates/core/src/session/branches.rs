use super::{
    Named, Session,
    reads::{Down, git_alone},
};
use crate::git::gone::Heard;
use crate::git::journal::{self, By, Recording};
use crate::{
    forge::{Forge, PullRequest, avatar},
    git::{Git, Refs},
    stack::{
        BranchInfo, BranchState, BranchStatus, Facts, Hop, IN_FLIGHT_ASKED, Page, Store, bases, in_flight,
        in_flight_over, of_pull_request, tidy, tidy_heard,
    },
    trace::timed,
};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// What origin said last, and when it was asked.
pub(super) type Answer = (Instant, Result<Arc<Heard>, String>);

/// Has the pictures of everybody in the list fetched.
fn faces(rows: &[BranchInfo]) {
    timed("avatars", || {
        avatar::fetch(rows.iter().filter_map(|i| i.pr.as_ref()).flat_map(|p| {
            p.author_avatar.iter().chain(p.reviewers.iter().filter_map(|r| r.avatar.as_ref())).cloned()
        }))
    });
}

impl Session {
    pub fn branch_status(&self) -> Result<(BranchStatus, Down)> {
        self.branch_status_over(&self.refs()?)
    }

    pub fn refs(&self) -> Result<Refs> {
        crate::stack::refs_over_trunk(self.git()?)
    }

    pub fn branch_status_over(&self, refs: &Refs) -> Result<(BranchStatus, Down)> {
        let git = self.git()?;
        git_alone(self.forge.as_ref(), |forge| crate::stack::branch_status_over(git, forge, refs))
    }

    /// By what origin answered since `since`.
    pub fn tidy(&self, since: Instant) -> Result<crate::flow::Report> {
        let heard = match self.git()?.has_origin()? {
            true => Some(self.hear(since)),
            false => None,
        };
        let tidy = |git: &Recording| match &heard {
            Some(heard) => {
                let heard = heard.as_ref();
                tidy_heard(git, self.forge.as_ref(), heard.map(Arc::as_ref).map_err(String::as_str))
            }
            None => tidy(git, self.forge.as_ref()),
        };
        journal::recorded(self.git()?, By::Window, "tidy up what merged", tidy)?.0
    }

    /// What a link to `branch` opens: its pull request, once there is one, or the branch here. Only reads.
    pub fn named(&self, branch: &str) -> Result<Named> {
        let here = self.git.as_ref().filter(|git| git.branch_exists(branch));
        if let Some(git) = &self.git
            && git.trunk()? == branch
        {
            return Ok(Named::Trunk);
        }
        let Some(git) = here else {
            return Ok(self.forge.pr_for_branch(branch)?.map_or(Named::Nothing, |pr| Named::Pr(pr.id)));
        };
        // What is here opens also while the host is away.
        let pr = crate::stack::pr_of(git, self.forge.as_ref(), branch).unwrap_or_else(|e| {
            tracing::info!(target: "murdock::ui", "whether {branch} has a pull request is not known: {e:#}");
            None
        });
        Ok(pr.filter(|pr| pr.state.stands_for_branch()).map_or(Named::Branch, |pr| Named::Pr(pr.id)))
    }

    /// Where origin's branches are, with what moved there brought in. Whoever asks for one that is as new as `since`
    /// takes the answer another got, so a refresh asks origin once, and once more where something that merged goes.
    fn hear(&self, since: Instant) -> Result<Arc<Heard>, String> {
        let mut last = self.origin.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, heard)) = last.as_ref().filter(|(asked, _)| *asked >= since) {
            return heard.clone();
        }
        let asked = Instant::now();
        let ask = || {
            let git = self.git()?;
            git.hear("origin", &self.told_by_origin(git)?)
        };
        let heard = timed("origin", ask).map(Arc::new).map_err(|e| format!("{e:#}"));
        if let Err(e) = &heard {
            tracing::info!(target: "murdock::git", "origin did not say where its branches are: {e}");
        }
        *last = Some((asked, heard.clone()));
        heard
    }

    /// The branches whose place on origin the rows go by.
    pub(super) fn told_by_origin(&self, git: &Git) -> Result<HashSet<String>> {
        let mut told = crate::stack::told_by_origin(git)?;
        told.extend(self.under.lock().unwrap_or_else(|e| e.into_inner()).values().flatten().cloned());
        Ok(told)
    }

    /// What a teammate pushed is here before the rows are read. Origin and the host are asked at once, and origin is
    /// waited for no longer than `patience` after the host has answered. Its answer moves the refs whenever it comes.
    pub fn catch_up(self: &Arc<Self>, since: Instant, patience: Duration) {
        let Some(git) = self.git.as_ref().filter(|_| !self.local_only()) else { return };
        if !git.has_origin().unwrap_or(false) {
            return;
        }
        let (session, cost) = (self.clone(), crate::trace::current());
        let (says, heard) = std::sync::mpsc::channel();
        crate::work::spawn("origin", move || {
            let _billed = cost.map(crate::trace::attach);
            says.send(session.hear(since).is_ok()).ok();
        });
        // The answer is kept, for the rows to be read from. One it does not give is told by them.
        self.forge.list_open_prs().ok();
        if heard.recv_timeout(patience).is_err() {
            tracing::info!(target: "murdock::git", "origin is slow: the rows are read without it");
        }
    }

    pub fn hop(&self) -> Option<Hop> {
        Store::load(self.git().ok()?).ok()?.hop
    }

    /// What `read` says of the host, or of the list it last gave where it does not answer. With none kept there is
    /// nothing to show instead.
    pub fn of_the_host<T>(&self, read: impl Fn(&dyn Forge) -> Result<T>) -> Result<(T, Down)> {
        git_alone(self.forge.as_ref(), |forge| {
            let stands_in = forge.is_away() && !self.forge.is_away();
            anyhow::ensure!(!stands_in || self.forge.last_rows().is_some(), "nothing kept");
            read(forge)
        })
    }

    #[cfg(test)]
    pub fn branch_states(&self) -> Result<(Vec<BranchInfo>, Down)> {
        let refs = match &self.git {
            Some(_) => Some(self.refs()?),
            None => None,
        };
        self.branch_states_over(refs.as_ref())
    }

    pub fn branch_states_over(&self, refs: Option<&Refs>) -> Result<(Vec<BranchInfo>, Down)> {
        let (Some(git), Some(refs)) = (&self.git, refs) else {
            let (open, offline) = self.of_the_host(|forge| forge.list_open_prs())?;
            let mut out: Vec<BranchInfo> = open
                .into_iter()
                .map(|pr| BranchInfo {
                    state: BranchState::Theirs {
                        author: if pr.author_is_me { "your".into() } else { pr.author.clone() },
                        review_requested: pr.waits_on_my_review(),
                        draft: pr.draft,
                    },
                    facts: Facts { host_only: true, ..Default::default() },
                    ..of_pull_request(&pr, "")
                })
                .collect();
            self.mark_bases(&mut out, offline.is_none());
            faces(&out);
            return Ok((out, offline));
        };
        let live: Vec<String> = self.checked_out().into_iter().map(|(branch, _)| branch).collect();
        let store = Store::load(git)?;
        let page = Page { offset: 0, limit: self.in_flight_looked.load(Relaxed) };
        let (read, offline) =
            git_alone(self.forge.as_ref(), |forge| in_flight_over(git, forge, &store, &live, page, refs))?;
        self.in_flight_left.store(read.unexamined, Relaxed);
        let mut out = read.rows;
        self.dress(&live, &mut out, offline.is_none());
        let mut branches: Vec<String> = refs.heads.keys().cloned().collect();
        branches.sort();
        *self.local_branches.write().unwrap_or_else(|e| e.into_inner()) = branches;
        // One that is behind origin has no row or does not say it there, so what it said last stands.
        let mut under = self.under.lock().unwrap_or_else(|e| e.into_inner());
        let mut said: HashMap<String, Vec<String>> = HashMap::new();
        for i in out.iter().filter(|i| i.facts.local) {
            for on in i.parent.iter().chain(&i.destinations) {
                said.entry(i.branch.clone()).or_default().push(on.clone());
            }
        }
        under.retain(|b, _| refs.heads.contains_key(b));
        under.extend(said);
        drop(under);
        faces(&out);
        Ok((out, offline))
    }

    /// The rows and the branch as they stand here now, with what the host last said: it is asked nothing. An error where
    /// its pull requests were never read.
    pub fn rows_unasked(&self) -> Result<(Vec<BranchInfo>, BranchStatus)> {
        crate::forge::cache::unasked(|| {
            self.forge.list_open_prs()?;
            let (git, refs) = (self.git()?, self.refs()?);
            let status = || crate::stack::branch_status_over(git, self.forge.as_ref(), &refs);
            let (status, cost) = (crate::forge::cache::as_here(status), crate::trace::current());
            let (read, branch) = std::thread::scope(|scope| {
                let branch = crate::work::spawn_scoped(scope, "branch", || {
                    let _billed = cost.map(crate::trace::attach);
                    status()
                });
                (self.branch_states_over(Some(&refs)), branch.join())
            });
            let (rows, down) = read?;
            // Not asked is not away: such rows would call its pull requests not known.
            anyhow::ensure!(down.is_none(), "not all of it was read before");
            Ok((rows, branch.unwrap_or_else(|_| Err(anyhow::anyhow!("reading the branch here panicked")))?))
        })
    }

    fn dress(&self, live: &[String], out: &mut [BranchInfo], online: bool) {
        for info in out.iter_mut() {
            info.current |= live.contains(&info.branch);
        }
        self.mark_bases(out, online);
    }

    fn mark_bases(&self, out: &mut [BranchInfo], online: bool) {
        let mine = self.bases.lock().unwrap_or_else(|e| e.into_inner()).clone();
        timed("bases", || bases::mark(out, online.then_some(self.forge.as_ref()), &mine, self.memo()));
    }

    fn memo(&self) -> &std::sync::Mutex<bases::Memo> {
        self.forge.bases_memo().unwrap_or(&self.bases_memo)
    }

    /// Which of the branches that merge stay, as others build on them.
    pub fn keep(&self) -> Result<bases::Keep<'_>> {
        let mine = self.bases.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Ok(match &self.git {
            Some(git) => bases::Keep::of(git, self.forge.as_ref())?.and(mine),
            None => bases::Keep::named(self.forge.as_ref(), mine),
        })
    }

    pub fn found_bases(&self) -> Vec<(String, &'static str)> {
        self.memo().lock().unwrap_or_else(|e| e.into_inner()).found()
    }

    pub fn bases_among(&self, items: &[bases::Item<'_>], online: bool) -> std::collections::HashSet<String> {
        let mine = self.bases.lock().unwrap_or_else(|e| e.into_inner()).clone();
        timed("bases", || bases::bases(online.then_some(self.forge.as_ref()), &mine, self.memo(), items))
    }

    /// Of the open `prs`, the branches that are bases, and those that something is stacked on here, as the window's rows
    /// have them. A pull request is where it goes, though its branch is tracked elsewhere, as a list of pull requests
    /// shows it there.
    pub fn bases_of(&self, prs: &[PullRequest], online: bool) -> (HashSet<String>, HashSet<String>) {
        let read = |git: &Git| anyhow::Ok((Store::load(git)?, git.refs()?));
        let (store, refs) = self.git.as_ref().map(read).transpose().unwrap_or_else(|e| {
            tracing::warn!(target: "murdock::stack", "which stacks are built here could not be read: {e:#}");
            None
        }).unwrap_or_default();
        let items: Vec<_> = prs.iter().map(|pr| bases::Item::of(pr, &store, &refs)).collect();
        let linked = items.iter().filter(|i| i.stacked).map(|i| i.destination.to_string()).collect();
        (self.bases_among(&items, online), linked)
    }

    pub fn in_flight_left(&self) -> usize {
        self.in_flight_left.load(Relaxed)
    }

    pub fn more_in_flight(&self) -> Result<Vec<BranchInfo>> {
        let Some(git) = &self.git else { return Ok(Vec::new()) };
        let live: Vec<String> = self.checked_out().into_iter().map(|(branch, _)| branch).collect();
        let store = Store::load(git)?;
        let page = Page { offset: self.in_flight_looked.load(Relaxed), limit: IN_FLIGHT_ASKED };
        let (read, offline) =
            git_alone(self.forge.as_ref(), |forge| in_flight(git, forge, &store, &live, page))?;
        self.in_flight_looked.fetch_add(page.limit, Relaxed);
        self.in_flight_left.store(read.unexamined, Relaxed);
        let mut out = read.rows;
        self.dress(&live, &mut out, offline.is_none());
        Ok(out)
    }
}
