//! Law: a comment on a line reaches the host only on the commit its lines were numbered on, and
//! then on that line; otherwise nothing is sent. One on a removed line, which is numbered on where the
//! branch left its base, reaches it only while the pull request goes into the branch it was read into
//! as well, and where the host names the commit they part at, only while that is the one it was read on.
//! This holds whoever sends it.
//!
//! Source: `docs/mobile.md`, "What was read is what is written on"; `docs/oracle.md`, 2026-12-14.
//! Domain: the head that was read and the one the host has now (the same, shortened to 12 or to 11,
//! a later one, none), the branch it was read into (the one it goes into, another, not said), the commit the two parted at (the same, another, not said), a push between the adapter's look and its write; a line of either side, a
//! range, a reply, a comment on the change; one comment or a review of several; the three hosts,
//! the fake. Held apart: a push between Bitbucket's last look and its write
//! (its API takes no commit); a base branch that itself moves under the same head on a host that does not
//! name the commit, which `oracle_remote_phone` judges, as origin is asked before one is sent.
//! Reference: `judge`, written from the law: it reads the requests that left and knows no adapter.
//! GitLab takes a line by its number on each side it is on; `row` has them from how the file was
//! edited, not from the diff. What GitLab takes was read off gitlab.com (`gitlab_http.rs`).
//! Production path: `Forge::comment`, which every single comment goes through `forge::post` to (the
//! window, the command line, the phone), and `Forge::submit_review`.
//! Prove it rejects: `a_comment_on_another_commit_or_line_would_fail`.

mod oracle;

use murdock_bitbucket::testing::{Route, Seen, Server, route, route_then, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::bitbucket::Bitbucket;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::github::GitHub;
use murdock_core::forge::gitlab::GitLab;
use murdock_core::forge::{
    CreatePr, Forge, InlineAnchor, NewComment, NewReview, Posting, ProviderKind, ReadAt,
};
use proptest::prelude::*;
use serde_json::{Value, json};

const READ: &str = "aaaaaaaaaaaabbbbbbbbbbbbccccccccccccdddd";
/// The commit the branch leaves `main` at, as GitLab says it.
const BASE: &str = "bbbbbbbbbbbbccccccccccccddddddddddddeeee";
const LATER: &str = "eeeeeeeeeeeebbbbbbbbbbbbccccccccccccdddd";
const PATH: &str = "new_name.py";
/// What the file was called before the change.
const WAS: &str = "old_name.py";
/// The change as GitLab answers it, of a file of rows 1 to 60: two lines added after row 5, row 20
/// removed, row 30 rewritten.
const DIFF: &str = include_str!("fixtures/gitlab_raw_diffs.txt");

/// The numbers the line `n` of one side has before and after the change.
fn row(new: bool, n: u32) -> (Option<u32>, Option<u32>) {
    let after = |old: u32| match old {
        1..=5 => Some(old),
        6..=19 => Some(old + 2),
        20 | 30 => None,
        _ => Some(old + 1),
    };
    match new {
        false => (Some(n), after(n)),
        true => ((1..=60).find(|old| after(*old) == Some(n)), Some(n)),
    }
}

/// The comment a reply answers, which is on the host.
const ROOT: u64 = 501;

/// What the host says its head is when it is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Now {
    Same,
    Short12,
    Short11,
    Later,
    Empty,
    Missing,
    /// The one that was read the first time it is asked, a later one from then on.
    MovesAfterOneLook,
}
const NOW: [Now; 7] =
    [Now::Same, Now::Later, Now::Short12, Now::Short11, Now::Empty, Now::Missing, Now::MovesAfterOneLook];

impl Now {
    fn said(self) -> Option<&'static str> {
        match self {
            Now::Same | Now::MovesAfterOneLook => Some(READ),
            Now::Short12 => Some(&READ[..12]),
            Now::Short11 => Some(&READ[..11]),
            Now::Later => Some(LATER),
            Now::Empty => Some(""),
            Now::Missing => None,
        }
    }
}

/// The head as the sender read it: in full, as Bitbucket shortens it, too short to name a commit,
/// or not known.
const READS: [Option<&str>; 4] = [Some(READ), Some("aaaaaaaaaaaa"), Some("aaaaaaaaaaa"), None];

/// The branch it was read into. The host has it go into `main`.
const INTO: [Option<&str>; 3] = [Some("main"), Some("release"), None];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Spot {
    Line(InlineAnchor),
    Reply,
    Change,
}

fn spot() -> impl Strategy<Value = Spot> {
    let line = (any::<bool>(), 1u32..60, 0u32..4).prop_map(|(new, last, up)| {
        let start = Some(last.saturating_sub(up)).filter(|s| *s > 0 && *s < last);
        let mut a = InlineAnchor::line(PATH, new.then_some(last), (!new).then_some(last));
        match new {
            true => a.start_to = start,
            false => a.start_from = start,
        }
        Spot::Line(a)
    });
    prop_oneof![4 => line, 1 => Just(Spot::Reply), 1 => Just(Spot::Change)]
}

/// Whether what was read of `spot` is so on the host: the commit, and the base for a removed line.
fn holds(host: ProviderKind, spot: &Spot, (read, into, base): Read, now: Now) -> bool {
    let removed = matches!(spot, Spot::Line(a) if a.to.is_none());
    let parts = host != ProviderKind::GitLab || base != Some(LATER);
    oracle::one_commit(read, now.said()) && (!removed || into == Some("main") && parts)
}

/// The commit a line was read on, the branch it was read into, and the commit those two part at.
type Read = (Option<&'static str>, Option<&'static str>, Option<&'static str>);
const READ_INTO_MAIN: Read = (Some(READ), Some("main"), Some(BASE));

fn at((commit, into, base): Read) -> Option<ReadAt> {
    Some(ReadAt { commit: commit?.into(), into: into.map(Into::into), base: base.map(Into::into) })
}

fn new(n: usize, s: &Spot, read: Read) -> NewComment {
    let (inline, parent) = match s {
        Spot::Line(a) => (Some(a.clone()), None),
        Spot::Reply => (None, Some(ROOT)),
        Spot::Change => (None, None),
    };
    NewComment { body: format!("note {n}"), head: at(read).filter(|_| inline.is_some()), inline, parent }
}

fn only(comments: &[NewComment]) -> NewReview<'_> {
    NewReview { comments, summary: None, verdict: None }
}

/// Send one as each sender does.
fn send(f: &dyn Forge, c: &NewComment) -> anyhow::Result<()> {
    f.comment(Posting::for_a_test(), 7, &c.body, &c.on()?).map(drop)
}

/// A request that created a comment, whichever host it was said to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Left {
    body: String,
    /// The place it names, and the commit it holds that place to.
    at: Option<InlineAnchor>,
    pin: Option<String>,
    reply: bool,
}

/// The law. `moving` is a host that moved between two looks: what left is judged, not how much.
fn judge(
    host: ProviderKind,
    read: Read,
    now: Now,
    asked: &[(String, Spot)],
    left: &[Left],
) -> Result<(), String> {
    let line = |s: &Spot| matches!(s, Spot::Line(_));
    let stopped =
        asked.iter().any(|(_, s)| line(s) && !holds(host, s, read, now)) || now == Now::MovesAfterOneLook;
    for l in left.iter().filter(|l| l.at.is_some()) {
        if asked.iter().any(|(body, s)| *body == l.body && !holds(host, s, read, now)) {
            return Err(format!("{} went to a line of another commit or base: {l:?}", l.body));
        }
        let pins = host != ProviderKind::Bitbucket;
        if pins && !oracle::one_commit(l.pin.as_deref(), read.0) {
            return Err(format!("{} is held to another commit than the one read: {l:?}", l.body));
        }
    }
    for (body, spot) in asked {
        let mine: Vec<&Left> = left.iter().filter(|l| l.body == *body).collect();
        let Spot::Line(a) = spot else {
            match mine[..] {
                [l] if l.at.is_none() && l.reply == (*spot == Spot::Reply) => continue,
                // It goes up with the rest of its review, which a moved line stops.
                [] if asked.len() > 1 && stopped => continue,
                _ => return Err(format!("{body} has no line and left as {mine:?}")),
            }
        };
        if !holds(host, spot, read, now) {
            continue;
        }
        let mut want = a.clone();
        if host == ProviderKind::GitLab {
            let new = a.to.is_some();
            let both = |n: Option<u32>| n.map_or((None, None), |n| row(new, n));
            (want.from, want.to) = both(a.to.or(a.from));
            (want.start_from, want.start_to) = both(a.start_to.or(a.start_from));
        }
        match mine[..] {
            [l] if l.at.as_ref() == Some(&want) => {}
            [] if asked.len() > 1 && stopped => {}
            _ => return Err(format!("{body} was written on {want:?} and left as {mine:?}")),
        }
    }
    Ok(())
}

const BB: &str = "/repositories/acme/widgets/pullrequests/7";
const GH: &str = "/repos/acme/widgets/pulls/7";
const GL: &str = "/projects/acme%2Fwidgets/merge_requests/7";

/// The pull request as `host` answers it.
fn pr(host: ProviderKind, head: Option<&str>) -> String {
    match host {
        ProviderKind::Bitbucket => json!({
            "id": 7, "title": "t", "state": "OPEN", "author": {"display_name": "Me", "uuid": "{me}"},
            "source": {"branch": {"name": "feat"}, "commit": head.map(|h| json!({ "hash": h }))},
            "destination": {"branch": {"name": "main"}}, "updated_on": "2026-01-01", "participants": [],
        }),
        ProviderKind::GitHub => json!({
            "number": 7, "title": "t", "state": "open", "user": {"login": "me"},
            "head": {"ref": "feat", "sha": head}, "base": {"ref": "main"},
        }),
        _ => json!({
            "iid": 7, "title": "t", "state": "opened", "source_branch": "feat", "target_branch": "main",
            "sha": head, "diff_refs": {"base_sha": BASE, "start_sha": "s0", "head_sha": head},
        }),
    }
    .to_string()
}

fn world(host: ProviderKind, now: Now) -> (Server, Box<dyn Forge>) {
    let first = pr(host, now.said());
    let then = if now == Now::MovesAfterOneLook { pr(host, Some(LATER)) } else { first.clone() };
    let look = |path: &str| route_then("GET", path, &[(200, &first), (200, &then)]);
    let note =
        r#"{"id":9,"body":"x","content":{"raw":"x"},"user":{"login":"me"},"author":{"username":"me"}}"#;
    let thread = format!(r#"{{"id":"D1","notes":[{{"id":{ROOT},"body":"root"}}]}}"#);
    let post = |path: String| route("POST", path, 201, note);
    let routes: Vec<Route> = match host {
        ProviderKind::Bitbucket => {
            vec![look(&format!("{BB}?fields=%2Bsource.commit.date")), post(format!("{BB}/comments"))]
        }
        ProviderKind::GitHub => vec![
            look(GH),
            post(format!("{GH}/comments")),
            post(format!("{GH}/comments/{ROOT}/replies")),
            post(format!("{GH}/reviews")),
            post("/repos/acme/widgets/issues/7/comments".into()),
        ],
        _ => vec![
            look(GL),
            route("GET", format!("{GL}/raw_diffs"), 200, DIFF),
            route("GET", format!("{GL}/discussions?per_page=100&page=1"), 200, format!("[{thread}]")),
            route("POST", format!("{GL}/discussions"), 201, thread.clone()),
            post(format!("{GL}/discussions/D1/notes")),
            post(format!("{GL}/notes")),
            route("GET", format!("{GL}/draft_notes?per_page=100&page=1"), 200, "[]"),
            post(format!("{GL}/draft_notes")),
            route("POST", format!("{GL}/draft_notes/bulk_publish"), 204, ""),
            route("DELETE", format!("{GL}/draft_notes/9"), 204, ""),
        ],
    };
    let server = serve(|_| {
        let me = r#"{"login":"me","username":"me","uuid":"{me}","display_name":"Me"}"#;
        routes.into_iter().chain([route("GET", "/user", 200, me)]).collect()
    });
    let repo = RepoRef { provider: Some(host), workspace: "acme".into(), repo: "widgets".into() };
    let forge: Box<dyn Forge> = match host {
        ProviderKind::Bitbucket => Box::new(Bitbucket::with_base_url(&server.base, repo, "me", "tok")),
        ProviderKind::GitHub => {
            Box::new(GitHub::with_base_url(&server.base, "https://github.com", repo, "tok"))
        }
        _ => Box::new(GitLab::with_base_url(&server.base, "https://gitlab.com", repo, "tok")),
    };
    (server, forge)
}

/// What each host was told, in one shape. Drafts GitLab was asked to take back still count: a line
/// comment of another commit must not get that far.
fn left(host: ProviderKind, seen: &[Seen]) -> Vec<Left> {
    let text = |v: &Value| v.as_str().map(str::to_string);
    let n = |v: &Value| v.as_u64().map(|n| n as u32);
    let mut out = Vec::new();
    for s in seen.iter().filter(|s| s.method == "POST" && !s.body.is_empty()) {
        let v: Value = serde_json::from_str(&s.body).unwrap();
        match host {
            ProviderKind::Bitbucket => {
                let i = &v["inline"];
                let at = i.is_object().then(|| InlineAnchor {
                    path: text(&i["path"]).unwrap(),
                    to: n(&i["to"]),
                    from: n(&i["from"]),
                    start_to: n(&i["start_to"]),
                    start_from: n(&i["start_from"]),
                });
                let body = text(&v["content"]["raw"]).unwrap();
                out.push(Left { body, at, pin: None, reply: v["parent"]["id"] == json!(ROOT) });
            }
            ProviderKind::GitHub => {
                // A review holds several, under one commit.
                let all = v["comments"].as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
                for c in all {
                    let old = c["side"] == "LEFT";
                    let side = |on: bool, k: &str| n(&c[k]).filter(|_| on);
                    let at = c.get("line").map(|_| InlineAnchor {
                        path: text(&c["path"]).unwrap(),
                        to: side(!old, "line"),
                        from: side(old, "line"),
                        start_to: side(!old, "start_line"),
                        start_from: side(old, "start_line"),
                    });
                    let pin = text(&v["commit_id"]).filter(|_| at.is_some());
                    let reply = s.path.ends_with(&format!("/{ROOT}/replies"));
                    out.push(Left { body: text(&c["body"]).unwrap(), at, pin, reply });
                }
            }
            _ => {
                let p = &v["position"];
                let range = &p["line_range"];
                let at = p.is_object().then(|| InlineAnchor {
                    path: text(&p["new_path"]).filter(|_| p["old_path"] == WAS).unwrap_or_default(),
                    to: n(&p["new_line"]),
                    from: n(&p["old_line"]),
                    start_to: n(&range["start"]["new_line"]),
                    start_from: n(&range["start"]["old_line"]),
                });
                if range.is_object() {
                    let end = |k: &str| range["end"][k].as_u64() == p[k].as_u64();
                    assert!(end("new_line") && end("old_line"), "a range ends on the comment's line: {p}");
                }
                let body = text(&v["body"]).or_else(|| text(&v["note"])).unwrap();
                let reply = s.path.contains("/discussions/D1/") || v["in_reply_to_discussion_id"] == "D1";
                out.push(Left { body, at, pin: text(&p["head_sha"]), reply });
            }
        }
    }
    out
}

fn hosts() -> impl Strategy<Value = ProviderKind> {
    prop::sample::select(&[ProviderKind::Bitbucket, ProviderKind::GitHub, ProviderKind::GitLab][..])
}

fn cases() -> proptest::test_runner::Config {
    let c = oracle::config();
    proptest::test_runner::Config { cases: c.cases / 4, ..c }
}

proptest! {
    #![proptest_config(cases())]

    #[test]
    fn a_line_comment_is_on_the_commit_it_was_read_on_or_nowhere(
        host in hosts(),
        commit in prop_oneof![2 => Just(Some(READ)), 3 => prop::sample::select(&READS[..])],
        into in prop_oneof![2 => Just(Some("main")), 3 => prop::sample::select(&INTO[..])],
        base in prop::sample::select(&[Some(BASE), Some(LATER), None][..]),
        now in prop_oneof![2 => Just(Now::Same), 5 => prop::sample::select(&NOW[..])],
        spots in prop::collection::vec(spot(), 1..4),
        review: bool,
    ) {
        let read = (commit, into, base);
        let spots = if review { spots } else { spots[..1].to_vec() };
        let (server, forge) = world(host, now);
        let all: Vec<NewComment> = spots.iter().enumerate().map(|(i, s)| new(i, s, read)).collect();
        let said = match review {
            true => forge.submit_review(7, &only(&all), &mut |_| Ok(())),
            false => send(forge.as_ref(), &all[0]),
        };
        let left = left(host, &server.seen.lock().unwrap());
        let asked: Vec<(String, Spot)> = all.into_iter().map(|c| c.body).zip(spots.clone()).collect();
        let judged = judge(host, read, now, &asked, &left);
        prop_assert!(judged.is_ok(), "{}", judged.unwrap_err());
        // Whoever sent it hears which of the two happened.
        let refused = spots.iter().any(|s| matches!(s, Spot::Line(_)) && !holds(host, s, read, now));
        if refused {
            let why = said.err().map(|e| e.to_string()).unwrap_or_default();
            let (commits, base) = ("there are new commits you have not read", "its base is another one now");
            let of_the_commit = !oracle::one_commit(commit, now.said());
            prop_assert!(
                why == commits && (of_the_commit || now == Now::MovesAfterOneLook)
                    || why.starts_with(base) && !of_the_commit,
                "{why}"
            );
        } else if now != Now::MovesAfterOneLook {
            prop_assert!(said.is_ok(), "{:#}", said.unwrap_err());
        }
    }

    /// The same of the fake, which the laws of the phone and the window's demo are judged on.
    #[test]
    fn the_fake_keeps_it_too(
        commit in prop::sample::select(&READS[..]),
        into in prop::sample::select(&INTO[..]),
        now in prop::sample::select(&NOW[..6]),
        last in 1u32..60,
        removed: bool,
    ) {
        let forge = FakeForge::new(ProviderKind::Bitbucket);
        let (source_branch, destination_branch) = ("feat".to_string(), "main".to_string());
        forge.create_pr(&CreatePr { source_branch, destination_branch, title: "t".into(), description: String::new(), draft: false, stays: false }).unwrap();
        match now.said() {
            Some(head) => forge.set_source_commit("feat", head),
            None => forge.says_no_head(),
        }
        let line = InlineAnchor::line(PATH, (!removed).then_some(last), removed.then_some(last));
        let c = NewComment { body: "x".into(), inline: Some(line.clone()), parent: None, head: at((commit, into, None)) };
        let went = forge.submit_review(1, &only(&[c]), &mut |_| Ok(())).is_ok();
        let on: Vec<_> = forge.comments(1).unwrap().into_iter().map(|c| c.inline).collect();
        let same = holds(ProviderKind::Bitbucket, &Spot::Line(line.clone()), (commit, into, None), now);
        prop_assert_eq!(went, same);
        prop_assert_eq!(on, if same { vec![Some(line)] } else { vec![] });
    }
}

#[test]
fn a_comment_on_another_commit_or_line_would_fail() {
    let at = InlineAnchor::line(PATH, Some(3), None);
    let asked = [("note 0".to_string(), Spot::Line(at.clone()))];
    let sent = |line: u32, pin: &str| {
        let at = Some(InlineAnchor::line(PATH, Some(line), None));
        vec![Left { body: "note 0".into(), at, pin: Some(pin.into()), reply: false }]
    };
    let gh = |now, left: &[Left]| judge(ProviderKind::GitHub, READ_INTO_MAIN, now, &asked, left);
    gh(Now::Same, &sent(3, READ)).unwrap();
    gh(Now::Later, &[]).unwrap();
    gh(Now::Later, &sent(3, LATER)).unwrap_err();
    gh(Now::Short11, &sent(3, READ)).unwrap_err();
    gh(Now::MovesAfterOneLook, &sent(3, LATER)).unwrap_err();
    gh(Now::Same, &sent(4, READ)).unwrap_err();
    gh(Now::Same, &[]).unwrap_err();
    gh(Now::Same, &[sent(3, READ), sent(3, READ)].concat()).unwrap_err();
    judge(ProviderKind::Bitbucket, READ_INTO_MAIN, Now::Later, &asked, &sent(3, "")).unwrap_err();
    let from = InlineAnchor::line(PATH, None, Some(3));
    let gone = [("note 0".to_string(), Spot::Line(from.clone()))];
    let left = [Left { body: "note 0".into(), at: Some(from), pin: Some(READ.into()), reply: false }];
    judge(ProviderKind::GitHub, READ_INTO_MAIN, Now::Same, &gone, &left).unwrap();
    judge(ProviderKind::GitHub, (Some(READ), Some("release"), None), Now::Same, &gone, &left).unwrap_err();
    let elsewhere = (Some(READ), Some("main"), Some(LATER));
    judge(ProviderKind::GitLab, elsewhere, Now::Same, &gone, &left).unwrap_err();
    let reply = [("note 0".to_string(), Spot::Reply)];
    judge(ProviderKind::GitHub, READ_INTO_MAIN, Now::Later, &reply, &[]).unwrap_err();
}
