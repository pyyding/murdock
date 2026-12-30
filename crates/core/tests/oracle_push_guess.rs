//! Law: a page read before a push, with the push's guess laid over it, shows each of its commits
//! pushed exactly when a read after the push says so, and with the guess taken off it is its read.
//!
//! Source: `docs/optimistic.md`, rule 3, 2026-12-17: after a push the header
//! no longer offered one, and the tag still said for a while that 4 commits were not pushed.
//! Domain: a branch of four commits; the host at any of them, the page read with the branch at
//! that one or any later, and the push sending any commit from the host's on: the one the page was
//! read at, an earlier one (a press queued before a commit), or a later one (a commit since the read).
//! Every case, not a sample: there are thirty.
//! Reference: a fresh `Session::load_pr` after the push, the read the guess stands for.
//! Production path: `PushShown::of_push`, what the window works out off its thread for each push it
//! guesses, and `PushShown::unpushed` / `sent`, what it draws by.
//! Prove it rejects: `a_guess_laid_only_on_a_page_read_at_the_pushed_commit_would_fail`.
//!
//! Law 2: once the push is in, the page's refs read again (`Session::on_origin`, for the page read
//! before it) say what a fresh read's do: the same host head, the same commits and files not
//! pushed, and lines not pushed exactly when it has some, as many.
//! Domain and reference: the same thirty cases, the branch made again under the page and sent (from
//! its first commit, from its last, or let go of back to what the host has), and the fresh read's
//! `on_origin`.
//! Production path: `Session::on_origin`, what the window runs off its thread when `origin/<branch>` moves.
//! Prove it rejects: `refs_read_by_the_page_before_the_push_would_fail`.

mod support;

use murdock_core::forge::fake::opens;
use std::sync::Arc;

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CreatePr, Forge as _, PrState, ProviderKind};
use murdock_core::git::journal::Recording;
use murdock_core::git::{Git, same_commit};
use murdock_core::session::{OnOrigin, PrDetail, PushShown, Session};
use support::{commit, sh};

const COMMITS: usize = 4;

struct World {
    _tmp: tempfile::TempDir,
    work: std::path::PathBuf,
    git: Recording,
    forge: Arc<FakeForge>,
    pr: u64,
    /// The branch's commits, oldest first.
    chain: Vec<String>,
}

fn world() -> World {
    let (tmp, work, git) = support::repo();
    sh(&work, &["checkout", "-q", "-b", "feat"]);
    let chain = (0..COMMITS)
        .map(|i| {
            commit(&work, &format!("f{i}.txt"), &format!("{i}\n"), &format!("Work {i}"));
            git.rev_parse("HEAD").unwrap()
        })
        .collect();
    let forge = Arc::new(FakeForge::new(ProviderKind::Bitbucket));
    let pr = forge.create_pr(&CreatePr { title: "t".into(), ..opens("feat", "main") }).unwrap().id;
    World { _tmp: tmp, work, git, forge, pr, chain }
}

impl World {
    /// The host has the branch at `sha`, as a push of it leaves it.
    fn host_at(&self, sha: &str) {
        sh(&self.work, &["push", "-q", "-f", "origin", &format!("{sha}:refs/heads/feat")]);
        sh(&self.work, &["fetch", "-q", "origin"]);
        self.forge.set_source_commit("feat", sha);
    }

    fn branch_at(&self, sha: &str) {
        sh(&self.work, &["reset", "-q", "--hard", sha]);
    }

    fn read(&self) -> PrDetail {
        Session::over(self.git.clone(), self.forge.clone()).unwrap().load_pr(self.pr).unwrap()
    }
}

/// What the page shows of each of its commits, by sha: not pushed or pushed.
fn shown(page: &PrDetail, push: &PushShown) -> Vec<(String, bool)> {
    page.commits.iter().map(|r| (r.commit.sha.clone(), push.unpushed(r))).collect()
}

/// The same commits as a read after the push says them.
fn after(page: &PrDetail, fresh: &PrDetail) -> Vec<(String, bool)> {
    page.commits
        .iter()
        .map(|r| {
            let then = fresh.commits.iter().find(|f| same_commit(&f.commit.sha, &r.commit.sha));
            (r.commit.sha.clone(), then.expect("a pushed branch keeps its commits").unpushed)
        })
        .collect()
}

/// What the window lays over a page read at `read_at` for a push of `tip`: the production path.
fn guess(git: &Git, page: &PrDetail, read_at: &str, tip: &str) -> PushShown {
    let commits = page.commits.iter().map(|r| r.commit.sha.clone()).chain([read_at.to_string()]);
    PushShown::of_push(git, tip, commits)
}

/// Every case: the host at `h`, the page read at `p >= h`, the push of `t >= h`.
fn cases() -> Vec<(usize, usize, usize)> {
    let mut all = Vec::new();
    for h in 0..COMMITS {
        for p in h..COMMITS {
            for t in h..COMMITS {
                all.push((h, p, t));
            }
        }
    }
    all
}

/// Runs the law over every case with `lay` as what the window lays, and says the first case it
/// breaks on.
fn law(w: &World, lay: impl Fn(&Git, &PrDetail, &str, &str) -> PushShown) -> Result<(), String> {
    for (h, p, t) in cases() {
        let (host, read_at, tip) = (&w.chain[h], &w.chain[p], &w.chain[t]);
        w.host_at(host);
        w.branch_at(read_at);
        let page = w.read();
        // With no guess, the page is its read.
        if shown(&page, &PushShown::default()) != after(&page, &page) {
            return Err(format!("h{h} p{p} t{t}: with no guess the page is not its read"));
        }
        let push = lay(&w.git, &page, read_at, tip);
        w.host_at(tip);
        let fresh = w.read();
        if shown(&page, &push) != after(&page, &fresh) {
            return Err(format!(
                "h{h} p{p} t{t}: shown {:?}, a read after the push says {:?}",
                shown(&page, &push),
                after(&page, &fresh)
            ));
        }
        // The page's lines are all on the host exactly when what it was read at is.
        let all_sent = push.sent(read_at);
        let fresh_ahead =
            fresh.ahead.is_some() && fresh.head.as_deref().is_some_and(|h| same_commit(h, read_at));
        if all_sent == fresh_ahead {
            return Err(format!("h{h} p{p} t{t}: the read-at commit is shown sent={all_sent}"));
        }
        if p == t && (fresh.ahead.is_some() || fresh.commits.iter().any(|c| c.unpushed)) {
            return Err(format!(
                "h{h} p{p} t{t}: a read after pushing the page's own commit still has it unpushed"
            ));
        }
    }
    Ok(())
}

#[test]
fn a_page_with_a_push_laid_over_it_shows_what_a_read_after_the_push_says() {
    let w = world();
    law(&w, guess).unwrap();
}

// Laid only there, a commit made after the read and pushed with it would leave the page saying "not
// pushed" until it is read again.
#[test]
fn a_guess_laid_only_on_a_page_read_at_the_pushed_commit_would_fail() {
    let w = world();
    let tip_only = |git: &Git, page: &PrDetail, read_at: &str, tip: &str| match same_commit(read_at, tip) {
        true => guess(git, page, read_at, tip),
        false => PushShown::default(),
    };
    assert!(law(&w, tip_only).is_err());
}

/// What the page draws of its refs, to compare.
fn said(o: &OnOrigin) -> (Option<String>, Vec<String>, Vec<String>, Option<usize>) {
    let mut unpushed: Vec<_> = o.unpushed.iter().cloned().collect();
    let mut files: Vec<_> = o.files.iter().cloned().collect();
    unpushed.sort();
    files.sort();
    (o.host.clone(), unpushed, files, o.ahead.as_ref().map(|a| a.lines))
}

fn refs_law(w: &World, refs: impl Fn(&World, &PrDetail, &str) -> OnOrigin) -> Result<(), String> {
    for (h, p, t) in cases() {
        let (host, read_at, tip) = (&w.chain[h], &w.chain[p], &w.chain[t]);
        w.host_at(host);
        w.branch_at(read_at);
        let page = w.read();
        w.host_at(tip);
        let now = refs(w, &page, read_at);
        let fresh = w.read();
        if said(&now) != said(&fresh.on_origin) {
            return Err(format!(
                "h{h} p{p} t{t}: the refs read again say {:?}, a fresh read {:?}",
                said(&now),
                said(&fresh.on_origin)
            ));
        }
        if !now.asked.is_after(page.on_origin.asked) {
            return Err(format!("h{h} p{p} t{t}: the refs read again are not the later"));
        }
    }
    Ok(())
}

/// `docs/stacking-model.md` decision 7: a commit that was on origin and was taken off there is not "not pushed".
#[test]
fn what_somebody_took_off_there_waits_for_no_push() {
    let w = world();
    let last = &w.chain[COMMITS - 1];
    w.host_at(last);
    w.branch_at(last);
    let origin = sh(&w.work, &["remote", "get-url", "origin"]);
    sh(std::path::Path::new(&origin), &["update-ref", "refs/heads/feat", &w.chain[0]]);
    sh(&w.work, &["fetch", "-q", "origin"]);
    w.forge.set_source_commit("feat", &w.chain[0]);
    let page = w.read();
    assert_eq!((page.on_origin.unpushed.len(), page.on_origin.ahead.is_none()), (0, true));
    assert!(page.commits.iter().any(|c| c.unpushed), "comments are still placed by what the host holds");
    // One made since does.
    commit(&w.work, "since", "since\n", "me: since");
    assert_eq!(w.read().on_origin.unpushed, [sh(&w.work, &["rev-parse", "HEAD"])].into());
}

fn read_again(w: &World, page: &PrDetail, read_at: &str) -> OnOrigin {
    let session = Session::over(w.git.clone(), w.forge.clone()).unwrap();
    session.on_origin(&page.pr, read_at, &page.diff, &page.on_origin).unwrap()
}

#[test]
fn a_pages_refs_read_again_after_a_push_say_what_a_fresh_read_does() {
    let w = world();
    refs_law(&w, read_again).unwrap();
}

#[test]
fn refs_read_by_the_page_before_the_push_would_fail() {
    let w = world();
    assert!(refs_law(&w, |_, page, _| page.on_origin.clone()).is_err());
}

/// The branch made again from commit `r` of the chain on: the same changes in other commits.
fn made_again(w: &World, r: usize, p: usize) -> String {
    sh(&w.work, &["checkout", "-q", "feat"]);
    w.branch_at(&w.chain[p]);
    sh(&w.work, &["reset", "-q", "--hard", &format!("{}~1", w.chain[r])]);
    for i in r..=p {
        commit(&w.work, &format!("f{i}.txt"), &format!("{i}\n"), &format!("Work {i}, again"));
    }
    w.git.rev_parse("HEAD").unwrap()
}

#[test]
fn a_page_over_rewritten_history_says_what_a_fresh_read_does() {
    let w = world();
    for (h, p) in (0..COMMITS).flat_map(|h| (h..COMMITS).map(move |p| (h, p))) {
        // Made again from its first commit on, from its last, or let go of back to what the host has.
        for made in [Some(0), Some(p), None] {
            w.host_at(&w.chain[h]);
            w.branch_at(&w.chain[p]);
            let page = w.read();
            let tip = match made {
                Some(r) => made_again(&w, r, p),
                None => w.chain[h].clone(),
            };
            w.branch_at(&tip);
            w.host_at(&tip);
            let now = read_again(&w, &page, &w.chain[p]);
            assert_eq!(said(&now), said(&w.read().on_origin), "h{h} p{p} {made:?}");
        }
    }
}

/// Made again and not sent, the page's commits are still not on the host, and the page says so.
#[test]
fn a_page_over_rewritten_history_is_not_pushed_until_it_is() {
    let w = world();
    w.host_at(&w.chain[1]);
    w.branch_at(&w.chain[3]);
    let page = w.read();
    made_again(&w, 3, 3);
    let now = read_again(&w, &page, &w.chain[3]);
    assert!(now.lacks(&w.chain[2]) && now.lacks(&w.chain[3]) && now.ahead.is_some());
    assert!(!now.lacks(&w.chain[1]));
}

/// A restack was pushed, and the host's answer still names the commit from before it. The page offers no force push of
/// what origin has already.
#[test]
fn a_host_that_still_names_the_commit_before_a_force_push_makes_nothing_unpushed() {
    let w = world();
    for (h, p) in (0..COMMITS).flat_map(|h| (h..COMMITS).map(move |p| (h, p))) {
        w.host_at(&w.chain[h]);
        w.branch_at(&w.chain[p]);
        let tip = made_again(&w, 0, p);
        w.host_at(&tip);
        w.forge.set_source_commit("feat", &w.chain[h]);
        let page = w.read();
        let refs = &page.on_origin;
        assert_eq!(refs.host.as_deref(), Some(&*tip), "h{h} p{p}");
        assert!(page.ahead.is_none() && refs.ahead.is_none() && refs.unpushed.is_empty(), "h{h} p{p}");
        assert!(page.commits.iter().all(|c| !c.unpushed), "h{h} p{p}");
        assert_eq!(page.sides.1, tip, "h{h} p{p}: the diff is of the same commit");
        assert!(page.head.as_deref().is_some_and(|at| same_commit(at, &tip)), "h{h} p{p}: and its head");
        // The host's own word is kept, so its next answer is seen to be another.
        let said = page.pr.source_commit.as_deref();
        assert!(said.is_some_and(|at| same_commit(at, &w.chain[h])), "h{h} p{p}: {said:?}");
    }
}

/// The branch stood at the host's commit before, and somebody may have put it back there: the host is believed once the
/// last push from here is a while ago, or where the last move of it was not from here.
#[test]
fn a_branch_that_was_put_back_is_where_the_host_says() {
    for theirs in [false, true] {
        let w = world();
        w.host_at(&w.chain[1]);
        w.branch_at(&w.chain[1]);
        let again = made_again(&w, 0, 1);
        if theirs {
            let origin = w.work.parent().unwrap().join("origin.git");
            sh(&w.work, &["push", "-q", "origin", "feat:refs/heads/apart"]);
            sh(&origin, &["update-ref", "refs/heads/feat", &again]);
            sh(&w.work, &["fetch", "-q", "origin"]);
        } else {
            w.host_at(&again);
            support::pushed_ago(&w.work, "feat", 11);
        }
        w.forge.set_source_commit("feat", &w.chain[1]);
        assert_eq!(w.read().on_origin.host.as_ref(), Some(&w.chain[1]), "theirs: {theirs}");
    }
}

/// One that is declined keeps its commits, whatever its branch was made into since.
#[test]
fn a_declined_one_keeps_its_own_commits() {
    let w = world();
    w.host_at(&w.chain[1]);
    w.branch_at(&w.chain[1]);
    let again = made_again(&w, 0, 1);
    w.host_at(&again);
    w.forge.set_source_commit("feat", &w.chain[1]);
    w.forge.set_state("feat", PrState::Declined);
    let page = w.read();
    assert_eq!(page.commits.last().map(|c| c.commit.sha.clone()), Some(w.chain[1].clone()));
}

/// A teammate's force push that was not fetched yet is not taken for an old answer.
#[test]
fn a_head_that_origin_was_never_seen_at_is_the_hosts_word() {
    let w = world();
    w.host_at(&w.chain[1]);
    w.branch_at(&w.chain[1]);
    let theirs = made_again(&w, 0, 1);
    w.branch_at(&w.chain[1]);
    w.forge.set_source_commit("feat", &theirs);
    assert_eq!(w.read().on_origin.host, Some(theirs));
}
