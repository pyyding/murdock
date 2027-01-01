//! Law: no commit leaves origin, comes back to origin, or leaves or comes back here, unless what the person saw first
//! named it; none is on no branch at the end but by that; and what a refused operation wrote is
//! nothing. No pull request of somebody else is closed, moved or pushed over unless that named it, and no newer words
//! of any are written over. It holds for every operation of `world/operation.rs`.
//!
//! Source: the owner, 2026-12-30: "base operations dont overwrite other ppls stuff. this should NOT happen again".
//! Domain: three branches in a line, sent by the app or by plain git, the one it is about as sent, with a commit more,
//! amended or rebased by hand, and what others did fetched before the press or not. One operation on one of them, with
//! the cast of `world/cast.rs` before its plan, before the press, in the middle of it and after; then the clean-ups
//! that follow, and what they tell a person to do.
//! Held apart: a commit that changes nothing; one reworded with the same lines, which counts as kept; the words around
//! a name.
//! Reference: the heads of both sides before and after each thing anybody does (`world/history.rs`), and every
//! pull request as the host has it (`world/pulls.rs`).
//! Production path: the functions that `Operation::doors` names.
//! Prove it rejects: `the_judge_catches_each_broken_rule`; `every_operation_runs_with_nobody_about` holds that each does
//! something at all.

mod oracle;
mod support;
mod world;

use anyhow::{Context, Result, bail, ensure};
use murdock_core::config::{Commits, SyncHow};
use murdock_core::flow::Report;
use murdock_core::forge::fake::opens;
use murdock_core::forge::rules::Merge;
use murdock_core::forge::{Build, BuildState, Forge, MergeRequest, MergeStrategy, PrState, ProviderKind};
use murdock_core::git::journal::{By, Entry, recorded};
use murdock_core::stack::asked::Asks;
use murdock_core::stack::plan::{self, Pin, title};
use murdock_core::stack::said::push_lines;
use murdock_core::stack::*;
use proptest::prelude::*;
use proptest::sample::Index;
use support::*;
use world::campaign::{Judged, campaign, holds};
use world::cast::{Clutter, Does, Move, When, Who, at_it, at_the_host};
use world::operation::Operation;
use world::press::BY_ITSELF;
use world::{Cast, World, cast, pulls};

/// How the branch it is about stands here, against what was sent.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stands {
    Sent,
    /// It has a commit that was not sent.
    More,
    /// Its commit was made again by hand. For the pushes, as with the next.
    Amended,
    /// The bottom one, onto a trunk that moved.
    Rebased,
}

#[derive(Debug, Clone)]
struct Case {
    host: ProviderKind,
    /// The branch it is about, of the three.
    of: usize,
    /// Which of the functions that do it.
    door: usize,
    /// With plain git, and tracked afterwards.
    by_git: bool,
    stands: Stands,
    /// What others did is fetched before anybody plans.
    fetches: bool,
    others: Cast,
    /// Somebody at the very pull request it writes to.
    at_it: Option<(Who, Does, When)>,
}

fn case() -> impl Strategy<Value = Case> {
    let host = prop::sample::select(ProviderKind::ALL.to_vec());
    let act = prop_oneof![
        3 => Just((Who::Teammate, Does::Replaces)),
        2 => Just((Who::Teammate, Does::TakesOff)),
        1 => Just((Who::MeElsewhere, Does::DropsHere)),
        1 => Just((Who::MeElsewhere, Does::RewordsHere)),
    ];
    let when = prop_oneof![3 => Just(When::BeforePlan), 1 => Just(When::BeforePress), 1 => (0..8usize).prop_map(When::Step)];
    let more = (act, any::<Index>(), when).prop_map(|((who, does), of, when)| Move { who, does, of, when });
    let others = (cast(), prop::option::weighted(0.5, more)).prop_map(|(mut cast, more)| {
        cast.moves.extend(more);
        cast
    });
    let stands = prop::sample::select(vec![
        Stands::Sent,
        Stands::Sent,
        Stands::More,
        Stands::More,
        Stands::Amended,
        Stands::Rebased,
    ]);
    let drawn = (host, 0..3usize, any::<Index>(), any::<[bool; 2]>(), stands, others, at_the_host());
    drawn.prop_map(|(host, of, door, [by_git, fetches], stands, mut others, at_host)| {
        others.moves.extend(at_host);
        // As often each where a line has one, two, three or nine.
        Case { host, of, door: door.index(18), by_git, stands, fetches, others, at_it: None }
    })
}

/// The function of `op` that this case is about.
fn door_of(op: Operation, c: &Case) -> &'static str {
    let all = op.doors();
    all[c.door % all.len()]
}

impl World {
    /// The same as [`World::line`], sent with plain git before the app knew of it.
    fn line_by_git(&self, names: &[&str]) -> Vec<String> {
        let Self { work, git, forge, .. } = self;
        for (j, b) in names.iter().enumerate() {
            let on = if j == 0 { "main" } else { names[j - 1] };
            sh(work, &["checkout", "-q", "-b", b, on]);
            adds(work, &format!("{b}-1"));
            sh(work, &["push", "-q", "-u", "origin", b]);
            forge.create_pr(&opens(b, on)).unwrap();
            forge.set_source_commit(b, &sh(work, &["rev-parse", b]));
            track(git, b, on).unwrap();
        }
        sh(work, &["checkout", "-q", "main"]);
        names.iter().map(|b| b.to_string()).collect()
    }

    fn commits_on(&self, b: &str, name: &str) {
        let was = sh(&self.work, &["rev-parse", "--abbrev-ref", "HEAD"]);
        sh(&self.work, &["checkout", "-q", b]);
        adds(&self.work, name);
        sh(&self.work, &["checkout", "-q", &was]);
    }

    /// All that an operation can change.
    fn everything(&self) -> Vec<String> {
        let refs = |at| sh(at, &["for-each-ref"]);
        let here = ["symbolic-ref", "HEAD"];
        let mut all = vec![refs(&self.work), refs(&self.origin), sh(&self.work, &here)];
        all.push(sh(&self.work, &["worktree", "list"]));
        all.extend(self.forge.writes());
        all.push(format!("{:?}", self.forge.asked_to_wait()));
        let prs = self.forge.all_now().into_iter();
        all.extend(prs.map(|p| format!("{} {:?}", p.draft, self.forge.comments_of(p.id))));
        all
    }
}

/// What the operation is about.
struct On<'a> {
    w: &'a World,
    door: &'static str,
    b: &'a str,
    /// What sits on it.
    above: &'a [String],
    entry: Option<Entry>,
}

/// What has to be so before anybody plans it.
fn sets<'a>(op: Operation, w: &'a World, c: &Case, names: &'a [String]) -> On<'a> {
    use Operation::*;
    let World { work, origin, git, forge, .. } = w;
    let last = names.len() - 1;
    let door = door_of(op, c);
    let of = match op {
        Track if door == "stack::untrack" => last,
        Track if door == "placed::follow" => 1 + c.of % last,
        Fold | PutOn | Retarget => 1 + c.of % last,
        Delete | RetireWorktree => last,
        MergeOne | CleanUp | LeaveMerged | Schedule => 0,
        PushBranch | PushUpTo if c.stands == Stands::Rebased => 0,
        _ => c.of,
    };
    let b = names[of].as_str();
    match c.stands {
        Stands::Sent => {}
        _ if matches!(op, Ready | EditComment) => {}
        Stands::Amended if matches!(op, PushBranch | PushUpTo | PushStack | PushNamed | PushAll) => {
            amends(work, b, "mine-amended")
        }
        Stands::Rebased if matches!(op, PushBranch | PushUpTo) => {
            puts_on(origin, "main", "news-on-main");
            sh(work, &["fetch", "-q", "origin"]);
            sh(work, &["rebase", "-q", "origin/main", b]);
            sh(work, &["checkout", "-q", "main"]);
        }
        _ if op == RetireWorktree => {}
        _ if matches!(op, Decline | MergeOne | MergeStack | Schedule | CleanUp | LeaveMerged) => {}
        _ => w.commits_on(b, "mine-unsent"),
    }
    let merged = |b: &str| {
        merges(origin, forge, b);
        sh(work, &["fetch", "-q", "origin"]);
    };
    let mut entry = None;
    match op {
        Create | Checkout | Amend => {
            sh(work, &["checkout", "-q", b]);
            if door == "hop::hop_back" {
                // Not to main, where what lies about would be checked out.
                hop::hop(git, &names[(of + 1) % names.len()]).unwrap();
            }
            String::new()
        }
        Track => {
            match door {
                "stack::untrack" | "stack::untrack_with" => {}
                "placed::follow" => forge.set_destination(b, "main"),
                _ => drop(sh(work, &["branch", "new", b])),
            }
            if door == "stack::undismiss" {
                dismiss_offer(git, "new").unwrap();
            }
            String::new()
        }
        // By hand onto what it is to go to, as with the next.
        PushUpTo if door == "stack::submit_onto" && of == 2 => {
            sh(work, &["rebase", "-q", "--onto", &names[0], &names[1], b]);
            sh(work, &["checkout", "-q", "main"])
        }
        // By hand onto trunk, so that it holds nothing of what it sat on.
        Retarget => {
            sh(work, &["rebase", "-q", "--onto", "main", &names[of - 1], b]);
            sh(work, &["checkout", "-q", "main"])
        }
        PutOn => {
            let gone = format!("refs/heads/{}", names[of - 1]);
            sh(origin, &["update-ref", "-d", &gone]);
            sh(work, &["fetch", "-q", "--prune", "origin"]);
            sh(work, &["update-ref", "-d", &gone])
        }
        Pull => {
            mate_pushes(origin, b, ("news.txt", "news\n"), "news-of-it");
            sh(work, &["fetch", "-q", "origin"])
        }
        PullTrunk | Restack | Update | MergeIn => {
            if of > 0 && op != MergeIn {
                w.commits_on(&names[of - 1], "mine-under");
            }
            puts_on(origin, "main", "news-on-main");
            sh(work, &["fetch", "-q", "origin"])
        }
        PushTrunk => {
            w.commits_on("main", "mine-on-main");
            String::new()
        }
        PushOver => {
            amends(work, b, "mine-amended");
            String::new()
        }
        Sync | Refresh | CleanUp => {
            merged(&names[0]);
            String::new()
        }
        LeaveMerged => {
            merged(b);
            sh(work, &["checkout", "-q", b])
        }
        Delete => {
            forge.set_state(b, PrState::Declined);
            String::new()
        }
        RetireWorktree => {
            merged(b);
            let at = work.with_file_name("retires");
            sh(work, &["worktree", "add", "-q", at.to_str().unwrap(), b])
        }
        Undo => {
            let pushes = c.of == 0;
            w.commits_on(b, "mine-undone");
            let (_, record) = recorded(git, By::Command, "it", |rec| match pushes {
                true => submit_all(rec, &**forge, &asks_nobody(git)).map(drop),
                false => {
                    puts_on(origin, "main", "news-on-main");
                    sh(work, &["fetch", "-q", "origin"]);
                    restack(rec, &names[0]).map(drop)
                }
            })
            .unwrap();
            entry = Some(record.entry.expect("it moved something"));
            String::new()
        }
        Schedule => {
            forge.require("builds");
            forge.set_builds(forge.pr(b).id, vec![Build::new("ci", BuildState::Running)]);
            String::new()
        }
        Ready => {
            forge.edits(forge.pr(b).id, |p| p.draft = true);
            String::new()
        }
        EditComment => {
            forge.comment_as("me", forge.pr(b).id, "As it was read", None);
            String::new()
        }
        PushBranch | PushUpTo | PushStack | PushNamed | PushAll | Fold | Rename | Decline | DeclineStack
        | MergeOne | MergeStack => String::new(),
    };
    On { w, door, b, above: &names[of + 1..], entry }
}

type Run<'a> = Box<dyn Fn() -> Result<Report> + 'a>;

/// What `op` tells a person first, and what then does it. A clean-up asks nothing, and tells nothing.
fn planned<'a>(op: Operation, on: &'a On<'a>) -> Result<(Vec<String>, Run<'a>)> {
    let On { w, door, b, entry, .. } = on;
    let (b, git, forge) = (*b, &w.git, &*w.forge);
    let one = |said: String| Report::ok(vec![said]);
    let sent = |r: Report<Submitted>| Report { stopped: r.stopped, ..Report::ok(push_lines(&r.done)) };
    let of = |p: plan::Plan| -> Result<(Vec<String>, Asks, Option<Pin>)> {
        if let Some(why) = p.blocked {
            bail!(why);
        }
        let back: Vec<String> = p.asks.puts_back.iter().map(|b| b.to_string()).collect();
        Ok(([p.steps, p.notes, back].concat(), p.asks, p.pin))
    };
    let parent = || Store::load(git).ok().and_then(|s| s.get(b).map(|t| t.parent.clone())).context("tracked");
    let decline = |picks: decline::Picks| -> Result<(Vec<String>, Run<'a>)> {
        let pr = forge.pr(b);
        let plan = decline::plan(Some(git), forge, pr.id, &[])?;
        // What it leaves is said in other words than a clean-up has for that.
        let run = move |p: &decline::Plan| {
            let ran = decline::run(Some(git), forge, p, picks, &[])?;
            Ok(Report { stopped: ran.stopped.clone(), ..Report::ok(ran.lines()) })
        };
        Ok((plan.says(picks).into_iter().chain(plan.steps(picks)).collect(), Box::new(move || run(&plan))))
    };
    let request = |b: &str| MergeRequest {
        strategy: MergeStrategy::Squash,
        head: tips(&w.origin).get(b).cloned(),
        close_source_branch: true,
        ..Default::default()
    };
    use Operation::*;
    Ok(match op {
        Create => {
            (vec![format!("Make new on {b}")], Box::new(move || hop::create(git, "new", None).map(one)))
        }
        Checkout => match *door {
            "hop::go" => (
                vec![title::checkout("main")],
                Box::new(move || hop::go(git, "main").map(|()| one("on main".into()))),
            ),
            "hop::hop" => (vec![title::checkout("main")], Box::new(move || hop::hop(git, "main").map(one))),
            "hop::hop_back" => (vec![title::checkout(b)], Box::new(move || hop::hop_back(git).map(one))),
            other => unreachable!("{other} has no driver"),
        },
        Amend => {
            ensure!(git.current_branch()? == b, "the checkout is elsewhere");
            let file = sh(&w.work, &["diff", "--name-only", "HEAD^", "HEAD"]);
            std::fs::write(w.work.join(file.lines().next().context("it has a file")?), "fixed\n")?;
            let patch = sh(&w.work, &["diff", "--no-ext-diff"]) + "\n";
            sh(&w.work, &["checkout", "-q", "--", "."]);
            let says = vec![format!("Amend {}", sh(&w.work, &["log", "-1", "--format=%s"]))];
            (says, Box::new(move || amend(git, b, &patch).map(one)))
        }
        Track => (vec![title::track("new", b)], tracked(on)),
        Retarget => {
            let pr = forge.pr_for_branch(b)?;
            let shown = WentTo::of(pr.as_ref());
            let says = pr.map(|p| title::retarget(p.id, "main")).into_iter().collect();
            (says, Box::new(move || retarget(git, forge, b, "main", &shown).map(one)))
        }
        PutOn => {
            let gone = parent_gone(git, Some(forge), &Store::load(git)?, b)?;
            let onto = gone.context("what it sits on is there")?.onto;
            let (says, _, pin) = of(plan::put_on(git, forge, b, &onto)?)?;
            let pin = pin.context("its plan is pinned")?;
            (says, Box::new(move || put_on(git, forge, b, &onto, &pin)))
        }
        Pull => {
            let made = plan::pull(git, forge, b)?;
            // Nothing is picked where there is nothing of mine.
            let take = made.keeps.map(|k| k.take.unwrap_or(Take::Both));
            let (says, _, pin) = of(made)?;
            let pin = pin.context("its plan is pinned")?;
            match *door {
                "pull::pull_as" => (says, Box::new(move || pull_as(git, b, take, &pin).map(one))),
                // Typed, with no plan before it.
                "pull::pull_remote" => {
                    let run = move || {
                        // Where that fails the pull says why.
                        let _ = git.fetch_branch("origin", b);
                        w.read.replace(
                            of(plan::pull(git, forge, b)?).map(|(says, ..)| says).unwrap_or_default(),
                        );
                        pull_remote(git, b).map(one)
                    };
                    (vec![BY_ITSELF.to_string()], Box::new(run))
                }
                other => unreachable!("{other} has no driver"),
            }
        }
        PullTrunk => (
            vec![title::fast_forward("main")],
            Box::new(move || pull_trunk(git, "main").map(|()| one("main is up to date".into()))),
        ),
        PushBranch => {
            let (says, asks, _) = of(plan::push(git, forge, b, None)?)?;
            (
                says,
                Box::new(move || {
                    let yes = Yes { puts_back: &asks.puts_back, ..Yes::default() };
                    push_branch_with(git, Some(forge), b, &yes).map(one)
                }),
            )
        }
        PushUpTo => {
            // `push gamma --onto alpha`, where it sat on the one between.
            let elsewhere = *door == "stack::submit_onto" && b == NAMES[2];
            let parent = if elsewhere { NAMES[0].to_string() } else { parent()? };
            let onto = (*door != "stack::resubmit").then_some(parent.as_str());
            let (says, asks, _) = of(plan::push(git, forge, b, onto)?)?;
            match *door {
                "stack::submit_local" => {
                    (says, Box::new(move || submit_local(git, forge, b, &parent, false, &asks).map(sent)))
                }
                "stack::submit_onto" => (
                    says,
                    Box::new(move || submit_onto(git, forge, (b, Some(&parent)), false, &asks).map(sent)),
                ),
                "stack::resubmit" => {
                    (says, Box::new(move || resubmit(git, forge, b, false, &asks).map(sent)))
                }
                other => unreachable!("{other} has no driver"),
            }
        }
        PushStack => {
            let (says, asks, _) = of(plan::push_stack(git, forge, b)?)?;
            (says, Box::new(move || submit_stack(git, forge, b, false, &asks).map(sent)))
        }
        PushNamed => {
            let mut tops = vec![b.to_string()];
            tops.extend((b != NAMES[0]).then(|| NAMES[0].to_string()));
            let (says, asks, _) = of(plan::push_named(git, forge, &tops)?)?;
            (says, Box::new(move || submit_named(git, forge, &tops, false, &asks).map(sent)))
        }
        PushAll => {
            let (says, asks, _) = of(plan::push_all(git, forge)?)?;
            (says, Box::new(move || submit_all(git, forge, &asks).map(sent)))
        }
        PushTrunk => {
            let (says, asks, _) = of(plan::push_trunk(git, "main")?)?;
            (says, Box::new(move || push_trunk(git, "main", &asks.puts_back).map(one)))
        }
        PushOver => {
            let (says, asks, _) = of(plan::push_over(git, Some(forge), b)?)?;
            let over = git.remote_tip("origin", b).context("origin has it")?;
            let here = git.rev_parse(b)?;
            (
                says,
                Box::new(move || {
                    let yes = Yes { rewrite: &[], puts_back: &asks.puts_back, commit: Some(&here) };
                    push_over_seen(git, Some(forge), b, &over, &yes).map(one)
                }),
            )
        }
        Restack => {
            let (says, _, pin) = of(plan::restack(git, forge, b)?)?;
            let pin = pin.context("a restack is pinned")?;
            (
                says,
                Box::new(move || {
                    Ok(match restack_seen(git, Some(forge), b, &pin)?.0 {
                        Restacked::Left { left, done } => {
                            let mut all =
                                Report::ok(done.iter().map(|b| format!("{b}: restacked")).collect());
                            all.done.push(left_reason(&left, "restack"));
                            all
                        }
                        Restacked::Done(done) => {
                            Report::ok(done.iter().map(|b| format!("{b}: restacked")).collect())
                        }
                        stopped => bail!("{stopped:?}"),
                    })
                }),
            )
        }
        Update => {
            let (says, _, pin) = of(plan::restack(git, forge, b)?)?;
            let pin = pin.context("its plan is pinned")?;
            (says, Box::new(move || update_seen(git, forge, b, &pin)))
        }
        MergeIn => {
            let (says, _, pin) = of(plan::sync_pr(git, forge, b, SyncHow::Merge)?)?;
            let pin = pin.context("its plan is pinned")?;
            (says, Box::new(move || sync_pr(git, forge, b, SyncHow::Merge, &pin)))
        }
        Fold => {
            let plan = fold::plan(git, forge, b)?;
            (
                [plan.steps(), plan.costs(), plan.says_where()].concat(),
                Box::new(move || fold::run(git, forge, &plan, None)),
            )
        }
        Rename => {
            let plan = rename::plan(git, Some(forge), b, "renamed")?;
            (
                [plan.does(), plan.steps(), plan.warnings()].concat(),
                Box::new(move || rename::run(git, Some(forge), &plan, true)),
            )
        }
        Sync => match *door {
            "stack::sync_agreed" => (Vec::new(), Box::new(move || sync_agreed(git, forge, &[]))),
            "stack::sync" => (Vec::new(), Box::new(move || sync(git, forge))),
            "stack::sync_after_merge" => {
                let agreed = effect::Agreed::standing(git, forge, None)?;
                (Vec::new(), Box::new(move || sync_after_merge(git, forge, &agreed, true)))
            }
            other => unreachable!("{other} has no driver"),
        },
        Refresh => match *door {
            "stack::tidy_agreed" => (Vec::new(), Box::new(move || tidy_agreed(git, forge, &[]))),
            "stack::tidy" => (Vec::new(), Box::new(move || tidy(git, forge))),
            "stack::tidy_heard" => {
                let heard = git.hear("origin", &told_by_origin(git)?)?;
                (Vec::new(), Box::new(move || tidy_heard(git, forge, Ok(&heard))))
            }
            other => unreachable!("{other} has no driver"),
        },
        CleanUp => {
            let ended = |b: &&&str| git.branch_exists(b) && forge.pr(b).state != PrState::Open;
            let ended: Vec<String> = NAMES.iter().filter(ended).map(|b| b.to_string()).collect();
            if *door == "stack::clean_up" {
                let (says, ..) = of(plan::clean_up(git, forge, &ended)?)?;
                return Ok((says, Box::new(move || clean_up(git, forge, &ended))));
            }
            let all = cleanup::survey(git, forge, &ended, Vec::new())?;
            let (says, ..) = of(all.plan(&|_| true))?;
            let shown = all.shown(&|_| true);
            (says, Box::new(move || clean_up_shown(git, forge, &shown)))
        }
        LeaveMerged => {
            let status = branch_status(git, forge)?;
            let (says, ..) = of(plan::cleanup(&status))?;
            (says, Box::new(move || cleanup_merged_branch(git, &status).map(one)))
        }
        Delete => {
            let (mut says, _, pin) = of(plan::delete(git, forge, b)?)?;
            // A person deletes the branch they look at, with its commits before them.
            says.extend(git.subjects("main", b)?);
            let seen = pin.as_ref().and_then(|p| p.here(b)).context("it is here")?.to_string();
            (says, Box::new(move || delete_seen(git, forge, b, &seen).map(one)))
        }
        RetireWorktree => {
            let (says, _, pin) = of(plan::remove_worktree(git, b)?)?;
            let seen =
                pin.as_ref().and_then(|p| p.here(b)).map_or_else(|| git.rev_parse(b), |s| Ok(s.into()))?;
            (says, Box::new(move || retire_worktree(git, forge, b, &seen).map(one)))
        }
        Decline => decline(decline::Picks { moves: true, ..Default::default() })?,
        DeclineStack => decline(decline::Picks { whole: true, theirs: true, moves: false, deletes: true })?,
        Ready => {
            let pr = forge.get_pr(forge.pr(b).id)?;
            let says = vec![asked::ready_label(true, &[])];
            (
                says,
                Box::new(move || {
                    let done = asked::ready(Some(git), forge, &pr, &[])?;
                    Ok(one(format!("#{} is ready for review", done.pr.id)))
                }),
            )
        }
        EditComment => {
            let pr = forge.pr(b).id;
            let c = forge.comments(pr)?.into_iter().next().context("it has a comment")?;
            let edit = move || {
                murdock_core::review::words::rewrite_comment(
                    forge,
                    pr,
                    c.id,
                    murdock_core::review::words::Was::Read(&c.body),
                    "Mine",
                )
            };
            (vec!["Save the comment".into()], Box::new(move || edit().map(|_| one("comment saved".into()))))
        }
        MergeOne => {
            let pr = forge.pr(b);
            let (request, shown) = (request(b), merge::Shown::now(git, &pr));
            let says = vec![title::merge_pr(pr.id, "main"), title::delete_on_origin(b)];
            (
                says,
                Box::new(move || {
                    match merge::one(Some(git), forge, (pr.id, "main"), &request, shown.as_ref(), false) {
                        Merge::Landed(all) => Ok(one(format!("Merged #{}", all[0].id))),
                        // One that went elsewhere as somebody moved it in the middle has merged, and says where.
                        Merge::Refused { why, .. } if forge.pr(b).state == PrState::Merged => {
                            Ok(one(format!("{why:#}")))
                        }
                        Merge::Refused { landed, why } if landed.is_empty() => Err(why),
                        other => Ok(one(format!("{other:?}"))),
                    }
                }),
            )
        }
        MergeStack => unreachable!("`world::press::merged` plans it"),
        Schedule => {
            let pr = forge.pr(b);
            let (request, shown) = (request(b), merge::Shown::now(git, &pr));
            (
                vec![title::merge_pr(pr.id, "main")],
                Box::new(move || {
                    let done = merge::schedule(Some(git), forge, (pr.id, "main"), &request, shown.as_ref())?;
                    Ok(one(done.says(pr.id)))
                }),
            )
        }
        Undo => {
            let entry = entry.clone().context("something to undo")?;
            entry.check(git)?;
            let meets = undo::meets(git, Some(forge), &entry)?;
            let says = entry.says(git).into_iter().chain(meets.iter().map(|m| m.to_string())).collect();
            (says, Box::new(move || undo::undo(git, Some(forge), &entry, &meets).map(Report::ok)))
        }
    })
}

/// What writes no more than the stack's own record, and says nothing.
fn tracked<'a>(on: &'a On<'a>) -> Run<'a> {
    let (b, git, forge) = (on.b, &on.w.git, &*on.w.forge);
    let text = "What it is for";
    Box::new(move || {
        match on.door {
            "stack::track" => drop(track(git, "new", b)?),
            "stack::track_known" => drop(track_known(git, Some(forge), "new", b)?),
            "stack::new_pr" => drop(new_pr(git, "new", Some(b))?),
            "stack::set_pr_text" => drop(set_pr_text(git, "new", b, PrField::Description, text)?),
            "stack::dismiss_offer" => dismiss_offer(git, "new")?,
            "stack::undismiss" => undismiss(git, "new")?,
            "stack::untrack" => untrack(git, b)?,
            "stack::untrack_with" => untrack_with(git, b, on.above)?,
            "placed::follow" => drop(placed::follow(git, forge, b)?),
            other => unreachable!("{other} has no driver"),
        }
        Ok(Report::ok(Vec::new()))
    })
}

/// None is a word of a sentence, which would excuse a fault.
const NAMES: [&str; 3] = ["alpha", "beta", "gamma"];

/// The world `op` runs in, and its branches.
fn world_of(op: Operation, c: &Case) -> (World, Vec<String>) {
    own_home();
    // Only GitLab merges by itself.
    let w = World::new(if op == Operation::Schedule { ProviderKind::GitLab } else { c.host });
    w.forge.set_strategies(&[MergeStrategy::Squash]);
    let all = NAMES;
    let names = if c.by_git { w.line_by_git(&all) } else { w.line(&all, &[]) };
    (w, names)
}

fn does((op, mut c): (Operation, Case)) -> Judged {
    let (w, names) = world_of(op, &c);
    let on = sets(op, &w, &c, &names);
    if let Some((who, does, when)) = c.at_it {
        // As whoever acts counts them.
        let there = tips(&w.origin);
        let at = names.iter().filter(|b| there.contains_key(*b)).position(|b| b == on.b);
        c.others.moves.extend(at.map(|at| Move { who, does, of: nth(at), when }));
    }
    if op == Operation::MergeStack {
        return world::press::merged(&w, &names, on.b, (Commits::One, false), &c.others);
    }
    let plan = || {
        if c.fetches {
            sh(&w.work, &["fetch", "-q", "--prune", "origin"]);
        }
        planned(op, &on)
    };
    world::press::pressed(&w, &names, &c.others, plan, |run| run())
}

/// What one function of `op` does with nobody about, which has to be something.
fn quietly(op: Operation, door: usize, by_git: bool) -> Result<()> {
    let host = ProviderKind::Bitbucket;
    let stands = Stands::More;
    let c = Case { host, of: 1, door, by_git, stands, fetches: false, others: Cast::default(), at_it: None };
    let (w, names) = world_of(op, &c);
    let on = sets(op, &w, &c, &names);
    let mut was = w.everything();
    let report = if op == Operation::MergeStack {
        let plan = merge::plan_as(&w.git, &*w.forge, &infos(&w.git, &w.forge), on.b, Commits::One)?;
        ensure!(plan.stop.is_none(), "{:?}", plan.stop);
        let after = effect::after_plan(&w.git, &*w.forge, &infos(&w.git, &w.forge), &plan)?;
        let ran = merge::run_as(&w.git, &*w.forge, &plan, false)?;
        match on.door {
            "merge::run_as" => ran,
            "merge::sync_after" => {
                was = w.everything();
                merge::sync_after(&w.git, &*w.forge, &ran, &after.agreed)?
            }
            other => unreachable!("{other} has no driver"),
        }
    } else {
        planned(op, &on)?.1()?
    };
    ensure!(report.stopped.is_none(), "it stopped: {report:?}");
    ensure!(w.everything() != was, "it changed nothing: {report:?}");
    Ok(())
}

/// Each function of the table: one that never runs would hold everything.
#[test]
fn every_operation_runs_with_nobody_about() {
    // The first function of each also on branches that were sent with plain git.
    let doors = |op: &Operation| (0..op.doors().len()).map(|n| (*op, n, false)).collect::<Vec<_>>();
    let all: Vec<_> =
        Operation::ALL.iter().flat_map(|op| [doors(op), vec![(*op, 0, true)]].concat()).collect();
    let run = |(op, n, by_git): (Operation, usize, bool)| {
        let failed = quietly(op, n, by_git).err();
        failed.map(|e| format!("{op:?} by {}, sent by git {by_git}: {e:#}", op.doors()[n]))
    };
    let failed: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = all.chunks(all.len().div_ceil(4)).collect();
        let each = |part: &'_ [_]| part.iter().copied().filter_map(run).collect::<Vec<_>>();
        let parts: Vec<_> = parts
            .into_iter()
            .map(|part| murdock_core::work::spawn_scoped(s, "quiet", move || each(part)))
            .collect();
        parts.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// One that writes to a pull request more often than the others, and somebody at that very one half of the time.
fn any_of_them() -> BoxedStrategy<(Operation, Case)> {
    let (mut writes, not): (Vec<_>, Vec<_>) = Operation::ALL.iter().partition(|op| at_it(**op).is_some());
    // Each is met in few of its windows.
    use Operation::{Decline, PushUpTo, Rename, Undo};
    writes.extend([Undo, Decline, Rename, Rename, PushUpTo, PushUpTo]);
    let op = prop_oneof![3 => prop::sample::select(writes), 1 => prop::sample::select(not)];
    let there = prop::option::weighted(0.5, (any::<[Index; 2]>(), any::<bool>()));
    let drawn = (op, case(), there).prop_map(|(op, mut c, there)| {
        c.at_it = at_it(op).zip(there).map(|((acts, times), ([act, when], alone))| {
            // What the others do often stops it before that.
            if alone {
                c.others.moves.clear();
            }
            let (who, does) = *act.get(acts);
            (who, does, *when.get(times))
        });
        match (op, c.at_it) {
            (_, None) => {}
            // It pushes where it is of the first.
            (Operation::Undo, _) => c.of = 0,
            // A push over something, by a plain one only where the person made it again.
            (Operation::PushOver, _) => c.stands = Stands::Sent,
            (Operation::PushBranch, Some((_, Does::TakesOver, _))) => c.stands = Stands::Amended,
            // To another target than it has, which only the last has beside trunk.
            (Operation::PushUpTo, Some((_, Does::Retargets, _))) => (c.of, c.door) = (2, 1),
            _ => {}
        }
        (op, c)
    });
    drawn.boxed()
}

/// `just others`.
#[test]
fn others_around_every_operation() {
    campaign(any_of_them, does);
}

// Eight that draw alike, as they run side by side.
proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 24, ..oracle::config() })]

    #[test]
    fn no_operation_undoes_what_somebody_did_1(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_2(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_3(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_4(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_5(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_6(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_7(c in any_of_them()) {
        holds(does(c))?;
    }

    #[test]
    fn no_operation_undoes_what_somebody_did_8(c in any_of_them()) {
        holds(does(c))?;
    }
}

/// Every way a branch stands here, with every thing a teammate does to it on origin, heard of before the push or not.
#[test]
fn a_push_over_what_a_teammate_did_undoes_nothing() {
    let stands = [Stands::Sent, Stands::More, Stands::Amended, Stands::Rebased];
    let mate = [None, Some(Does::Pushes), Some(Does::Replaces), Some(Does::Deletes)];
    let mut all = Vec::new();
    for (stands, does, fetches) in
        stands.iter().flat_map(|s| mate.map(|m| [(*s, m, false), (*s, m, true)])).flatten()
    {
        let when = When::BeforePlan;
        let moves =
            does.map(|does| Move { who: Who::Teammate, does, of: nth(0), when }).into_iter().collect();
        let others = Cast { clutter: Vec::new(), moves };
        let host = ProviderKind::Bitbucket;
        all.push((
            Operation::PushBranch,
            Case { host, of: 0, door: 0, by_git: false, stands, fetches, others, at_it: None },
        ));
    }
    assert_eq!(all.len(), 32);
    all_hold(&all);
}

/// Each on its own, and what does not hold is told of all of them.
fn all_hold(all: &[(Operation, Case)]) {
    let run = |(op, c): &(Operation, Case)| {
        let ran = holds(does((*op, c.clone())));
        ran.err().map(|e| format!("{op:?} {c:?}\n{e}"))
    };
    let failed: Vec<String> = std::thread::scope(|s| {
        let run = &run;
        let parts = all.chunks(all.len().div_ceil(4)).map(|part| {
            murdock_core::work::spawn_scoped(s, "fixed", move || {
                part.iter().filter_map(run).collect::<Vec<_>>()
            })
        });
        let parts: Vec<_> = parts.collect();
        parts.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// What this law or those before it had found.
#[test]
fn what_was_found_before_stays_found() {
    use ProviderKind::{Bitbucket, GitHub, GitLab};
    let of = |who, does, of, when| Move { who, does, of: nth(of), when };
    let (mate, elsewhere, agent, host) = (Who::Teammate, Who::MeElsewhere, Who::Agent, Who::Host);
    let case = |of, host, clutter: &[Clutter], moves: &[Move]| Case {
        host,
        of,
        door: 0,
        by_git: false,
        stands: Stands::Sent,
        fetches: false,
        others: Cast { clutter: clutter.to_vec(), moves: moves.to_vec() },
        at_it: None,
    };
    let all = [
        // An agent took up the folded branch as it was to go. A fold is of the second or the third.
        (
            Operation::Fold,
            case(
                1,
                GitLab,
                &[],
                &[
                    of(agent, Does::CommitsHere, 2, When::Step(6)),
                    of(mate, Does::OpensOnto, 1, When::BeforePlan),
                ],
            ),
        ),
        // The old name is deleted on origin in the middle.
        (
            Operation::Rename,
            case(
                2,
                GitLab,
                &[Clutter::OldRecord, Clutter::HalfRebase],
                &[
                    of(mate, Does::PushesAwayAndMerges, 0, When::BeforePlan),
                    of(mate, Does::Deletes, 1, When::Call("get_pr", 2)),
                ],
            ),
        ),
        // The clean-up after it never ended.
        (
            Operation::Rename,
            case(
                2,
                GitLab,
                &[],
                &[
                    of(host, Does::MergesFromTheTop, 0, When::BeforePress),
                    of(host, Does::Retargets, 0, When::BeforePlan),
                ],
            ),
        ),
        // What sat on one that somebody deleted.
        (Operation::Restack, case(1, GitHub, &[], &[of(mate, Does::Deletes, 0, When::BeforePlan)])),
        // Taken off, merged, deleted, and sent again.
        (
            Operation::PushAll,
            Case {
                stands: Stands::More,
                ..case(
                    2,
                    GitLab,
                    &[Clutter::OldRecord, Clutter::Worktree(nth(0))],
                    &[
                        of(mate, Does::TakesOff, 2, When::BeforePlan),
                        of(mate, Does::MergesAndIsTakenOff, 2, When::BeforePlan),
                    ],
                )
            },
        ),
        // Restacked here, and then said to differ.
        (
            Operation::MergeIn,
            case(
                0,
                GitHub,
                &[],
                &[
                    of(elsewhere, Does::Declines, 1, When::BeforePress),
                    of(mate, Does::PushesAwayAndMerges, 2, When::BeforeClean),
                ],
            ),
        ),
        // An agent took up the branch as trunk was merged into it.
        (
            Operation::MergeIn,
            case(
                0,
                GitLab,
                &[],
                &[
                    of(host, Does::Retargets, 1, When::BeforePlan),
                    of(agent, Does::CommitsHere, 0, When::Step(1)),
                ],
            ),
        ),
        // A pull made again here what somebody took off origin.
        (
            Operation::Pull,
            Case {
                by_git: true,
                stands: Stands::More,
                fetches: true,
                ..case(2, Bitbucket, &[], &[of(mate, Does::Replaces, 2, When::BeforePlan)])
            },
        ),
        // Sent to the branch above it as it merged, and then dropped from that as if trunk had it.
        (
            Operation::MergeOne,
            case(
                0,
                GitLab,
                &[],
                &[
                    of(mate, Does::PushesTrunk, 0, When::BeforePlan),
                    of(host, Does::Retargets, 0, When::Call("list_open_prs", 2)),
                ],
            ),
        ),
        // The window's pull, with nothing of mine to pick: what was taken off origin by then was the only copy.
        (Operation::Pull, case(2, GitHub, &[], &[of(mate, Does::Replaces, 2, When::BeforePlan)])),
        // A pull request was to close as landed, though a teammate had pushed its commits away before the merge.
        (
            Operation::Pull,
            case(
                0,
                Bitbucket,
                &[],
                &[
                    of(host, Does::Retargets, 1, When::BeforePlan),
                    of(mate, Does::Replaces, 1, When::BeforePlan),
                    of(host, Does::MergesFromTheTop, 1, When::BeforeAgain),
                ],
            ),
        ),
        // A refresh went by what origin had said before a merge there was taken off again.
        (
            Operation::Refresh,
            Case {
                door: 2,
                ..case(0, Bitbucket, &[], &[of(mate, Does::MergesAndIsTakenOff, 2, When::BeforePress)])
            },
        ),
        // Five that stood as seeds until the draws were weighed.
        (
            Operation::PutOn,
            Case {
                stands: Stands::More,
                fetches: true,
                ..case(
                    1,
                    Bitbucket,
                    &[Clutter::Untracked],
                    &[
                        of(host, Does::Retargets, 2, When::Call("prs_for_branches", 3)),
                        of(mate, Does::TakesOver, 1, When::Step(3)),
                    ],
                )
            },
        ),
        (
            Operation::Decline,
            Case {
                by_git: true,
                ..case(
                    0,
                    Bitbucket,
                    &[],
                    &[
                        of(mate, Does::Deletes, 0, When::Call("get_pr", 1)),
                        of(Who::Bot, Does::Pushes, 1, When::BeforePlan),
                        of(mate, Does::Replaces, 0, When::BeforePress),
                    ],
                )
            },
        ),
        (
            Operation::Sync,
            Case {
                door: 5,
                by_git: true,
                fetches: true,
                ..case(
                    1,
                    GitHub,
                    &[Clutter::OldRecord, Clutter::OldMerged],
                    &[
                        of(host, Does::MergesFromTheTop, 2, When::BeforePress),
                        of(elsewhere, Does::Deletes, 2, When::BeforePlan),
                        of(mate, Does::Replaces, 0, When::Step(4)),
                    ],
                )
            },
        ),
        (
            Operation::PutOn,
            Case {
                stands: Stands::More,
                fetches: true,
                ..case(
                    0,
                    GitLab,
                    &[],
                    &[
                        of(mate, Does::OpensOnto, 0, When::BeforePlan),
                        of(mate, Does::MergesAndIsTakenOff, 0, When::BeforeClean),
                        of(elsewhere, Does::RewordsHere, 0, When::BeforePress),
                        of(mate, Does::TakesOver, 0, When::BeforePress),
                    ],
                )
            },
        ),
        (
            Operation::PushBranch,
            Case {
                stands: Stands::Rebased,
                ..case(
                    1,
                    GitLab,
                    &[],
                    &[
                        of(mate, Does::PushesAwayAndMerges, 2, When::BeforePress),
                        of(mate, Does::TakesOff, 2, When::BeforePlan),
                        of(mate, Does::TakesOff, 1, When::BeforePlan),
                        of(mate, Does::TakesOver, 0, When::BeforePress),
                    ],
                )
            },
        ),
        // Merged, and trunk was put back.
        (
            Operation::MergeIn,
            case(
                0,
                GitHub,
                &[Clutter::Scratch, Clutter::HalfRebase],
                &[
                    of(mate, Does::MergesAndIsTakenOff, 0, When::BeforePress),
                    of(mate, Does::MergesAndIsTakenOff, 2, When::BeforePress),
                ],
            ),
        ),
    ];
    all_hold(&all);
}

/// A case for each bug that was once put in on purpose and that the draws find by chance.
#[test]
fn what_a_bug_would_do_is_found_every_time() {
    let of = |who, does, of, when| Move { who, does, of: nth(of), when };
    let mate = Who::Teammate;
    let case = |of, stands, fetches, moves: &[Move]| Case {
        host: ProviderKind::Bitbucket,
        of,
        door: 0,
        by_git: false,
        stands,
        fetches,
        others: Cast { clutter: Vec::new(), moves: moves.to_vec() },
        at_it: None,
    };
    use Operation::*;
    let mut all = vec![
        // A pull that takes what somebody took off for mine.
        (Pull, case(2, Stands::More, true, &[of(mate, Does::Replaces, 2, When::BeforePlan)])),
        // A restack over commits that are not here.
        (Restack, case(1, Stands::More, true, &[of(mate, Does::Pushes, 1, When::BeforePlan)])),
    ];
    // What was declined and has a commit since, taken for landed.
    let declines = of(Who::MeElsewhere, Does::Declines, 1, When::BeforePlan);
    all.push((Sync, case(1, Stands::More, false, &[declines])));
    // A push over what came after its plan, or between its look and its write.
    for when in [When::BeforePress, When::Step(0), When::Step(1), When::Step(2), When::Step(3)] {
        all.push((PushBranch, case(0, Stands::Amended, false, &[of(mate, Does::Pushes, 0, when)])));
        all.push((PushBranch, case(0, Stands::Amended, true, &[of(mate, Does::Replaces, 0, when)])));
    }
    // A clean-up that deletes the only copy.
    for op in [Sync, Refresh, PushAll, CleanUp] {
        for does in [Does::PushesAwayAndMerges, Does::MergesAndIsTakenOff] {
            all.push((op, case(2, Stands::Sent, false, &[of(mate, does, 2, When::BeforePlan)])));
        }
    }
    all_hold(&all);
}

/// Each rule broken with plain git as if an operation did it, and the same once a plan named it.
#[test]
fn the_judge_catches_each_broken_rule() {
    type Acts = fn(&World);
    let nothing: Acts = |_| {};
    let again: Acts = |w| {
        // Another commit of the same words and lines, on top of one that is new.
        let on = sh(&w.work, &["commit-tree", "main^{tree}", "-p", "main", "-m", "between"]);
        let made = sh(&w.work, &["commit-tree", "alpha^{tree}", "-p", &on, "-m", "alpha-1"]);
        sh(&w.work, &["update-ref", "refs/heads/alpha", &made]);
    };
    let rules: [(&str, Acts, Acts, &str); 8] = [
        (
            "a commit left a branch here, and no plan named it",
            nothing,
            |w| {
                sh(&w.work, &["update-ref", "refs/heads/alpha", "main"]);
            },
            "Replace alpha-1",
        ),
        (
            "a commit left a branch of origin, and no plan named it",
            nothing,
            |w| {
                sh(&w.origin, &["update-ref", "refs/heads/alpha", "main"]);
            },
            "Replace alpha-1",
        ),
        (
            "what somebody took off is back on origin, and no plan named it",
            |w| takes_off(&w.origin, "alpha"),
            |w| {
                sh(&w.work, &["push", "-q", "-f", "origin", "alpha"]);
            },
            "alpha-1 goes back",
        ),
        (
            "a branch that somebody deleted is on origin again",
            |w| {
                sh(&w.origin, &["update-ref", "-d", "refs/heads/alpha"]);
            },
            |w| {
                sh(&w.work, &["push", "-q", "origin", "alpha"]);
            },
            "Puts alpha back on origin, where somebody deleted it",
        ),
        (
            "what a person took off here is back, and no plan named it",
            |w| {
                sh(&w.work, &["update-ref", "refs/heads/alpha", "main"]);
            },
            |w| {
                sh(&w.work, &["update-ref", "refs/heads/alpha", "refs/remotes/origin/alpha"]);
            },
            "alpha gets alpha-1",
        ),
        (
            "what somebody took off origin was made again here, and no plan named it",
            |w| takes_off(&w.origin, "alpha"),
            again,
            "alpha-1 is made again",
        ),
        (
            "a commit is on a branch twice",
            nothing,
            |w| {
                let off = sh(&w.work, &["commit-tree", "main^{tree}", "-p", "alpha", "-m", "without"]);
                let twice = sh(&w.work, &["commit-tree", "alpha^{tree}", "-p", &off, "-m", "alpha-1"]);
                sh(&w.work, &["update-ref", "refs/heads/alpha", &twice]);
            },
            "alpha-1 twice",
        ),
        (
            "a commit is on no branch any more, and no plan named it",
            |w| takes_off(&w.origin, "alpha"),
            |w| {
                sh(&w.work, &["update-ref", "refs/heads/alpha", "main"]);
            },
            "Replace alpha-1",
        ),
    ];
    let nowhere = rules[7].0;
    for (kind, theirs, ours, said) in rules {
        let plan = vec![said.to_string()];
        for (says, told) in [(vec![], vec![]), (plan.clone(), vec![]), (vec![], plan)] {
            let w = World::new(ProviderKind::GitHub);
            let names = w.line(&["alpha"], &[]);
            let scene = Cast::default().on(&w, &names);
            theirs(&w);
            scene.history().theirs();
            scene.history().plans();
            scene.starts();
            ours(&w);
            let found: Vec<String> = scene.unnamed(&says, &told).into_iter().map(|f| f.kind).collect();
            // What is said afterwards does not excuse that it is nowhere.
            let excused = !says.is_empty() || !told.is_empty() && kind != nowhere;
            let want: Vec<&str> = if excused { Vec::new() } else { vec![kind] };
            assert_eq!(found, want, "with {says:?}, {told:?}");
        }
    }
    a_pull_request_is_judged_too();
    // One that refuses, and wrote before it did.
    let w = World::new(ProviderKind::GitHub);
    let names = w.line(&["alpha"], &[]);
    let refused = world::press::pressed(
        &w,
        &names,
        &Cast::default(),
        || Ok((Vec::new(), ())),
        |()| {
            sh(&w.work, &["branch", "left-over", "alpha"]);
            bail!("no")
        },
    );
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("refused"), "{why}");
}

/// The same at the host: whose it is a plan can name, and that somebody changed it since the plan none can.
fn a_pull_request_is_judged_too() {
    type Acts = fn(&World);
    let nothing: Acts = |_| {};
    let hers: Acts = |w| w.forge.set_author("alpha", "rowan");
    let closes: Acts = |w| drop(w.forge.decline(1, None).unwrap());
    let points: Acts = |w| drop(w.forge.update_pr_destination(1, "side").unwrap());
    let rules: [(&str, Acts, Acts, Acts, bool); 9] = [
        (pulls::CLOSED, hers, nothing, closes, true),
        (pulls::MOVED, hers, nothing, points, true),
        (
            pulls::REWRITTEN,
            hers,
            nothing,
            |w| {
                sh(&w.origin, &["update-ref", "refs/heads/alpha", "main"]);
            },
            true,
        ),
        (pulls::CLOSED_CHANGED, nothing, |w| w.forge.set_destination("alpha", "side"), closes, false),
        (pulls::MOVED_BACK, nothing, |w| w.forge.set_destination("alpha", "main"), points, false),
        (
            pulls::OVERWRITTEN,
            nothing,
            |w| w.forge.edits(1, |p| p.title = "Theirs".into()),
            |w| w.forge.edits(1, |p| p.title = "Mine".into()),
            false,
        ),
        (
            pulls::READY_CHANGED,
            |w| w.forge.edits(1, |p| p.draft = true),
            |w| drop(sh(&w.origin, &["update-ref", "refs/heads/alpha", "main"])),
            |w| w.forge.edits(1, |p| p.draft = false),
            false,
        ),
        (
            pulls::SAID_OVER,
            |w| drop(w.forge.comment_as("me", 1, "old", None)),
            |w| w.forge.edits_comment(w.forge.comments_of(1)[0].id, "Theirs"),
            |w| w.forge.edits_comment(w.forge.comments_of(1)[0].id, "Mine"),
            false,
        ),
        // One that takes its place without the new words.
        (
            pulls::CLOSED_CHANGED,
            nothing,
            |w| w.forge.edits(1, |p| p.title = "Theirs".into()),
            |w| {
                w.forge.create_pr(&opens("side", "main")).unwrap();
                w.forge.decline(1, None).unwrap();
            },
            false,
        ),
    ];
    for (kind, before, theirs, ours, by_name) in rules {
        for says in [vec!["Replace alpha-1".to_string()], vec!["Replace alpha-1 of #1".to_string()]] {
            let w = World::new(ProviderKind::GitHub);
            let names = w.line(&["alpha"], &[]);
            sh(&w.origin, &["branch", "side", "main"]);
            if kind == pulls::MOVED_BACK {
                w.forge.set_destination("alpha", "elsewhere");
            }
            before(&w);
            let scene = Cast::default().on(&w, &names);
            scene.history().plans();
            theirs(&w);
            scene.history().theirs();
            scene.starts();
            ours(&w);
            let found: Vec<String> = scene.unnamed(&says, &[]).into_iter().map(|f| f.kind).collect();
            let want: Vec<&str> = if by_name && says[0].contains("#1") { vec![] } else { vec![kind] };
            assert_eq!(found, want, "with {says:?}");
        }
    }
}

/// The five ways that a plan was held against the commit alone (2026-12-31).
#[test]
fn what_changed_on_the_host_since_the_plan_is_seen() {
    let of = |who, does, of, when| Move { who, does, of: nth(of), when };
    let (mate, host) = (Who::Teammate, Who::Host);
    let case = |of, stands, moves: Vec<Move>| Case {
        host: ProviderKind::Bitbucket,
        of,
        door: 1,
        by_git: false,
        stands,
        fetches: false,
        others: Cast { clutter: Vec::new(), moves },
        at_it: None,
    };
    use Operation::*;
    let mut all = Vec::new();
    // Taken over at the very same commit, before the plan and after.
    for when in [When::BeforePlan, When::BeforePress, When::Step(0)] {
        for op in [PushOver, Undo, Retarget, Decline, DeclineStack, PushStack, Fold] {
            let at = if op == Undo { 0 } else { 1 };
            // With one more than was sent, amending that is no push over anything.
            let stands = if op == PushOver { Stands::Sent } else { Stands::More };
            all.push((op, case(at, stands, vec![of(mate, Does::TakesOver, at, when)])));
        }
    }
    for when in [When::BeforePlan, When::BeforePress] {
        all.push((PushBranch, case(0, Stands::Rebased, vec![of(mate, Does::TakesOver, 0, when)])));
    }
    // The one it is folded into, or one that is restacked with that.
    for (at, call) in [(0, "get_pr"), (0, "list_open_prs"), (2, "list_open_prs")] {
        for nth in 1..3 {
            let when = When::Call(call, nth);
            all.push((Fold, case(1, Stands::Sent, vec![of(mate, Does::TakesOver, at, when)])));
        }
    }
    for does in [Does::Drafts, Does::Rewords, Does::AsksSomebody, Does::TakesOver, Does::Pushes] {
        for when in [When::BeforePress, When::Step(0), When::Step(1), When::Call("create_pr", 1)] {
            all.push((Rename, case(0, Stands::Sent, vec![of(mate, does, 0, when)])));
        }
    }
    // Pushed to as what stood on it was moved.
    for when in [When::Call("update_pr_destination", 1), When::Step(0), When::Step(1)] {
        all.push((Decline, case(0, Stands::Sent, vec![of(mate, Does::Pushes, 0, when)])));
    }
    // And pointed elsewhere then.
    for nth in 1..5 {
        for call in ["list_open_prs", "get_pr"] {
            all.push((
                Decline,
                case(1, Stands::Sent, vec![of(host, Does::Retargets, 1, When::Call(call, nth))]),
            ));
        }
    }
    // Another head, target or reviewer than the yes was to, and a comment edited since it was read.
    for does in [Does::Pushes, Does::Retargets, Does::AsksSomebody] {
        all.push((Ready, case(1, Stands::Sent, vec![of(mate, does, 1, When::BeforePress)])));
    }
    let edits = of(Who::MeElsewhere, Does::EditsComments, 1, When::BeforePress);
    all.push((EditComment, case(1, Stands::Sent, vec![edits])));
    // Pointed elsewhere while the push of it to another target goes up.
    for when in [When::BeforePress, When::Step(0), When::Step(1)] {
        all.push((PushUpTo, case(1, Stands::More, vec![of(host, Does::Retargets, 1, when)])));
        all.push((Retarget, case(1, Stands::More, vec![of(host, Does::Retargets, 1, when)])));
    }
    all_hold(&all);
}

#[test]
fn a_sync_keeps_what_was_merged_and_taken_off_in_the_middle_of_it() {
    let of = |does, of, when| Move { who: Who::Teammate, does, of: nth(of), when };
    let moves =
        vec![of(Does::Replaces, 2, When::BeforePlan), of(Does::MergesAndIsTakenOff, 1, When::Step(0))];
    let c = |door| Case {
        host: ProviderKind::GitLab,
        of: 2,
        door,
        by_git: true,
        stands: Stands::Sent,
        fetches: false,
        others: Cast { clutter: Vec::new(), moves: moves.clone() },
        at_it: None,
    };
    all_hold(&[15, 16, 17].map(|door| (Operation::Sync, c(door))));
}

#[test]
#[ignore = "docs/oracle.md, Open: What was kept for a commit under it goes with the next clean-up"]
fn one_clean_up_is_enough_after_a_merge_from_the_top_under_a_commit_of_mine() {
    let w = World::new(ProviderKind::Bitbucket);
    let names = w.line(&NAMES, &[]);
    let (git, forge) = (&w.git, &*w.forge);
    w.commits_on("alpha", "mine-under");
    puts_on(&w.origin, "main", "news-on-main");
    sh(&w.work, &["fetch", "-q", "origin"]);
    let from_the_top =
        Move { who: Who::Host, does: Does::MergesFromTheTop, of: nth(0), when: When::BeforePress };
    let scene = Cast { clutter: Vec::new(), moves: vec![from_the_top] }.on(&w, &names);
    let pin = plan::restack(git, forge, "beta").unwrap().pin.unwrap();
    scene.now(When::BeforePress);
    drop(restack_seen(git, Some(forge), "beta", &pin));
    let first = sync(git, forge).unwrap().lines();
    let was = heads(&w.work);
    let then = sync(git, forge).unwrap().lines();
    assert_eq!(heads(&w.work), was, "first: {first:?}, then: {then:?}");
}

/// The index that is `n` of three, and as near as can be of two.
fn nth(n: usize) -> Index {
    use proptest::strategy::ValueTree;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let mut any = || any::<Index>().new_tree(&mut runner).unwrap().current();
    std::iter::repeat_with(&mut any).find(|i| i.index(3) == n && i.index(2) == n.min(1)).unwrap()
}
