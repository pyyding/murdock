//! Bitbucket as a `Forge`, against an in-process HTTP server: request paths, methods, auth
//! header and bodies on the way out; pagination, async merge, the probe and error kinds on the
//! way back. The same shape of test is what a second host implementation would get.

use murdock_core::forge::fake::opens;
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use murdock_bitbucket::testing::{Seen, Server, route, route_then, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::bitbucket::{Bitbucket, Timeouts};
use murdock_core::forge::{
    BuildState, CommentOn, CreatePr, Declined, ErrorKind, Forge, InlineAnchor, Member, MergeAnswer,
    MergeRequest, Posting, PrState, ProviderKind, rules,
};
use serde_json::json;

const REPO: &str = "/repositories/acme/widgets/pullrequests";
/// What a pull request read by its number is asked for beside its own fields.
const DATED: &str = "?fields=%2Bsource.commit.date";
const SOON: Duration = Duration::from_secs(5);
const USER: &str = r#"{"uuid":"{me}","display_name":"Me"}"#;

fn pr_json(id: u64, state: &str, src: &str, dst: &str) -> String {
    format!(
        r#"{{"id":{id},"title":"pr {id}","state":"{state}","author":{{"display_name":"Me","uuid":"{{me}}"}},
        "source":{{"branch":{{"name":"{src}"}},"commit":{{"hash":"abc123abc123"}}}},
        "destination":{{"branch":{{"name":"{dst}"}}}},"updated_on":"2026-01-0{id}","participants":[
        {{"user":{{"display_name":"Me","uuid":"{{me}}"}},"role":"REVIEWER","approved":true}}]}}"#
    )
}

fn client(server: &Server) -> Bitbucket {
    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "widgets".into() };
    Bitbucket::with_base_url(&server.base, repo, "me@example.com", "tok")
}

#[test]
fn lists_across_pages_with_basic_auth_and_own_uuid() {
    let page2 = format!(
        "{REPO}?state=OPEN&pagelen=50&fields=%2Bvalues.participants%2C%2Bvalues.source.commit.date&page=2"
    );
    let server = serve(|base| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                format!(
                    "{REPO}?state=OPEN&pagelen=50&fields=%2Bvalues.participants%2C%2Bvalues.source.commit.date"
                ),
                200,
                format!(r#"{{"values":[{}],"next":"{base}{page2}"}}"#, pr_json(1, "OPEN", "a", "main")),
            ),
            route("GET", &page2, 200, format!(r#"{{"values":[{}]}}"#, pr_json(2, "OPEN", "b", "main"))),
        ]
    });
    let bb = client(&server);

    let prs = bb.list_open_prs().unwrap();
    assert_eq!(prs.iter().map(|p| p.id).collect::<Vec<_>>(), vec![1, 2]);
    assert!(prs[0].reviewer_is_me, "uuid from /user must match participants");
    assert!(prs[0].approved_by_me());

    let seen = server.seen.lock().unwrap();
    let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("me@example.com:tok"));
    assert!(seen.iter().all(|s| s.auth.as_deref() == Some(auth.as_str())), "{seen:?}");
    assert_eq!(seen.iter().filter(|s| s.path == "/user").count(), 1, "/user is looked up once");
}

#[test]
fn write_calls_hit_the_documented_endpoints_with_the_documented_bodies() {
    let declined = pr_json(7, "DECLINED", "feat", "main").replacen(
        '{',
        r#"{"reason":"Not now","closed_by":{"display_name":"Bo"},"#,
        1,
    );
    let server = serve(move |_| {
        vec![
            route("GET", "/user", 200, USER),
            route("POST", REPO, 201, pr_json(7, "OPEN", "feat", "main")),
            route("POST", format!("{REPO}/7/approve"), 200, "{}"),
            route("DELETE", format!("{REPO}/7/approve"), 204, ""),
            route("POST", format!("{REPO}/7/request-changes"), 200, "{}"),
            route("POST", format!("{REPO}/7/decline"), 200, declined.clone()),
            route("PUT", format!("{REPO}/7"), 200, pr_json(7, "OPEN", "feat", "parent")),
            route("GET", format!("{REPO}/7{DATED}"), 200, pr_json(7, "OPEN", "feat", "parent")),
            route(
                "POST",
                format!("{REPO}/7/comments"),
                201,
                r#"{"id":99,"content":{"raw":"hi"},"user":{"display_name":"Me"},"inline":{"path":"a.rs","to":3}}"#,
            ),
        ]
    });
    let bb = client(&server);

    let pr = bb
        .create_pr(&CreatePr { title: "t".into(), description: "d".into(), ..opens("feat", "main") })
        .unwrap();
    assert_eq!(pr.id, 7);
    bb.create_pr(&CreatePr { stays: true, ..opens("develop", "main") }).unwrap();
    bb.approve(7, "abc").unwrap();
    bb.unapprove(7).unwrap();
    bb.request_changes(7, "abc").unwrap();
    let pr = bb.decline(7, Some("Not now")).unwrap();
    let said = Declined { by: Some("Bo".into()), why: Some("Not now".into()) };
    assert_eq!((pr.state, pr.declined), (PrState::Declined, Some(said)));
    bb.decline(7, None).unwrap();
    assert_eq!(bb.update_pr_destination(7, "parent").unwrap().destination_branch, "parent");
    assert_eq!(bb.update_pr_text(7, Some("t2"), None).unwrap().id, 7, "the same PUT, with the text");
    let on = |a| CommentOn::line(a, Some(&"abc123abc123".into())).unwrap();
    let anchor = InlineAnchor::line("a.rs", Some(3), None);
    let c = bb.comment(Posting::for_a_test(), 7, "hi", &on(anchor)).unwrap();
    assert_eq!(c.id, 99);
    assert_eq!(c.inline.unwrap().to, Some(3));
    let mut range = InlineAnchor::line("a.rs", Some(9), None);
    range.start_to = Some(4);
    bb.comment(Posting::for_a_test(), 7, "range", &on(range)).unwrap();

    let json = |s: Seen| serde_json::from_str::<serde_json::Value>(&s.body).unwrap();
    let declines = server.find_all("POST", &format!("{REPO}/7/decline"));
    assert_eq!(json(declines[0].clone()), serde_json::json!({ "message": "Not now" }));
    assert!(!declines[1].body.contains("message"), "nothing typed, nothing sent");
    let base = json(server.find_all("POST", REPO)[1].clone());
    assert_eq!(base["close_source_branch"], false, "a base outlives a merge on the host's own page");
    let create = json(server.find("POST", REPO));
    assert_eq!(create["source"]["branch"]["name"], "feat");
    assert_eq!(create["close_source_branch"], true);
    let retarget = json(server.find("PUT", &format!("{REPO}/7")));
    assert_eq!(retarget["destination"]["branch"]["name"], "parent");
    let comments = server.find_all("POST", &format!("{REPO}/7/comments"));
    let (comment, ranged) = (json(comments[0].clone()), json(comments[1].clone()));
    assert_eq!(comment["content"]["raw"], "hi");
    assert_eq!(comment["inline"]["to"], 3);
    assert!(comment["inline"].get("start_to").is_none());
    assert_eq!(ranged["inline"]["to"], 9);
    assert_eq!(ranged["inline"]["start_to"], 4);
    server.find("DELETE", &format!("{REPO}/7/approve"));
    server.find("POST", &format!("{REPO}/7/request-changes"));
}

#[test]
fn replies_stay_on_their_threads_when_bitbucket_omits_the_inline_anchor() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                format!("{REPO}/7/comments?pagelen=100"),
                200,
                r#"{"values":[
                    {"id":503,"parent":{"id":502},"content":{"raw":"nested reply"}},
                    {"id":501,"inline":{"path":"src/a.rs","to":42},"content":{"raw":"root"}},
                    {"id":502,"parent":{"id":501},"content":{"raw":"reply"}}
                ]}"#,
            ),
            route(
                "POST",
                format!("{REPO}/7/comments"),
                201,
                r#"{"id":504,"parent":{"id":501},"content":{"raw":"answer"}}"#,
            ),
        ]
    });
    let bb = client(&server);
    let comments = bb.comments(7).unwrap();
    assert!(
        comments.iter().all(|c| c.inline.as_ref().is_some_and(|a| a.path == "src/a.rs" && a.to == Some(42)))
    );

    let posted = bb.comment(Posting::for_a_test(), 7, "answer", &CommentOn::Reply(501)).unwrap();
    assert_eq!(posted.parent, Some(501));
    let body = server.json("POST", &format!("{REPO}/7/comments"));
    assert_eq!(body["parent"]["id"], 501);
    assert_eq!(body["content"]["raw"], "answer");
    assert!(body.get("inline").is_none(), "a reply's parent carries its location");
}

/// 202 is Bitbucket taking the merge: over its own time limit, or into its merge queue. With a link to
/// follow or without, it is merged once Bitbucket shows it merged, and not before.
#[test]
fn a_merge_bitbucket_took_is_merged_only_when_bitbucket_shows_it() {
    for (with_poll, shows) in [(true, "OPEN"), (false, "OPEN"), (false, "MERGED")] {
        let server = serve(|base| {
            let merge = route("POST", format!("{REPO}/3/merge"), 202, r#"{"task_status":"PENDING"}"#);
            let (open, then) = (pr_json(3, "OPEN", "feat", "main"), pr_json(3, shows, "feat", "main"));
            vec![
                route("GET", "/user", 200, USER),
                route_then("GET", format!("{REPO}/3{DATED}"), &[(200, &open), (200, &open), (200, &then)]),
                match with_poll {
                    true => merge.with_location(format!("{base}{REPO}/3/merge/task-status/42")),
                    false => merge,
                },
                route("GET", format!("{REPO}/3/merge/task-status/42"), 200, r#"{"task_status":"PENDING"}"#),
            ]
        });
        let bb =
            client(&server).with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });
        let merge = rules::merge_into(
            &bb,
            3,
            "main",
            &MergeRequest { head: Some("abc123abc123".into()), ..Default::default() },
        );
        let body: serde_json::Value =
            serde_json::from_str(&server.find("POST", &format!("{REPO}/3/merge")).body).unwrap();
        assert_eq!(body["merge_strategy"], "squash");
        match (shows, merge) {
            ("MERGED", rules::Merge::Landed(landed)) => assert_eq!(landed[0].state, PrState::Merged),
            ("OPEN", rules::Merge::Unknown { landed, asked, .. }) => {
                assert!(landed.is_empty());
                assert_eq!(
                    asked.says(""),
                    "Asked just now, and Bitbucket does not show it merged yet. #3 may still merge."
                );
            }
            (_, other) => panic!("poll link {with_poll}, Bitbucket shows {shows}: {other:?}"),
        }
    }
}

/// Bitbucket's merge names no commit and no destination, so the last read before it is what holds the plan: anything
/// otherwise by then, and nothing is sent.
#[test]
fn bitbucket_never_receives_a_merge_of_what_changed_by_the_last_read() {
    let open = pr_json(3, "OPEN", "feat", "main");
    for (then, says) in [
        (pr_json(3, "OPEN", "feat", "release"), "#3 now targets release instead of main"),
        (pr_json(3, "DECLINED", "feat", "main"), "#3 is no longer open"),
        (open.replace("\"state\":\"OPEN\"", "\"state\":\"OPEN\",\"draft\":true"), "#3 is a draft"),
        (open.replace("abc123abc123", "def456def456"), "#3 is at def456def456 now"),
    ] {
        let server = serve(|_| {
            vec![
                route("GET", "/user", 200, USER),
                route_then("GET", format!("{REPO}/3{DATED}"), &[(200, &open), (200, &then)]),
                route("POST", format!("{REPO}/3/merge"), 200, pr_json(3, "MERGED", "feat", "main")),
            ]
        });
        let request = MergeRequest { head: Some("abc123abc123".into()), ..Default::default() };
        let merge = rules::merge_into(&client(&server), 3, "main", &request);
        assert!(server.find_all("POST", &format!("{REPO}/3/merge")).is_empty(), "{says}: {merge:?}");
        let rules::Merge::Refused { why, .. } = merge else { panic!("{says}: {merge:?}") };
        assert!(why.to_string().contains(says), "{says}: {why}");
    }
}

/// "If the merge task failed, an error will be returned": a merge Bitbucket took and then gave up
/// is refused, in Bitbucket's words, and nothing says it may still merge.
#[test]
fn a_merge_bitbucket_took_and_failed_is_refused() {
    let conflicts = r#"{"type":"error","error":{"message":"There are merge conflicts"}}"#;
    let moved = r#"{"type":"error","error":{"message":"The source branch has changed"}}"#;
    for (status, task, says) in [
        (400, conflicts, "There are merge conflicts"),
        (409, moved, "The source branch has changed"),
        (200, r#"{"task_status":"FAILED"}"#, "the merge failed"),
    ] {
        let server = serve(|base| {
            let open = pr_json(3, "OPEN", "feat", "main");
            vec![
                route("GET", "/user", 200, USER),
                route("GET", format!("{REPO}/3{DATED}"), 200, open),
                route("POST", format!("{REPO}/3/merge"), 202, r#"{"task_status":"PENDING"}"#)
                    .with_location(format!("{base}{REPO}/3/merge/task-status/42")),
                route("GET", format!("{REPO}/3/merge/task-status/42"), status, task),
            ]
        });
        let bb =
            client(&server).with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });
        match rules::merge_into(
            &bb,
            3,
            "main",
            &MergeRequest { head: Some("abc123abc123".into()), ..Default::default() },
        ) {
            rules::Merge::Refused { landed, why } => {
                let why = format!("{why:#}");
                assert!(landed.is_empty());
                assert!(why.starts_with("Bitbucket took #3 and then did not merge it"), "{why}");
                assert!(why.contains(says) && !why.contains("may still merge"), "{why}");
            }
            other => panic!("the poll answered {status} {task}: {other:?}"),
        }
        assert_eq!(server.find_all("GET", &format!("{REPO}/3/merge/task-status/42")).len(), 1);
    }
}

#[test]
fn errors_carry_the_host_message() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "POST",
                format!("{REPO}/4/merge"),
                400,
                r#"{"type":"error","error":{"message":"There are merge conflicts"}}"#,
            ),
            route(
                "GET",
                format!("{REPO}/5{DATED}"),
                401,
                r#"{"error":{"message":"API Token provided has no Bitbucket scopes"}}"#,
            ),
        ]
    });
    let bb = client(&server);

    let err = bb.merge(4, &MergeRequest::default()).unwrap_err().to_string();
    assert!(err.contains("400") && err.contains("There are merge conflicts"), "{err}");
    let err = bb.get_pr(5).unwrap_err().to_string();
    assert!(
        err.contains("401") && err.contains("credentials rejected") && err.contains("no Bitbucket scopes"),
        "{err}"
    );
}

#[test]
fn pr_for_branch_queries_every_state_and_prefers_open() {
    let path = format!(
        "{REPO}?state=OPEN&state=MERGED&state=DECLINED&state=SUPERSEDED&sort=-updated_on&pagelen=50&q=source.branch.name%3D%22feat%22&fields=%2Bvalues.participants%2C%2Bvalues.source.commit.date"
    );
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                &path,
                200,
                format!(
                    r#"{{"values":[{},{}]}}"#,
                    pr_json(9, "MERGED", "feat", "main"),
                    pr_json(8, "OPEN", "feat", "main")
                ),
            ),
        ]
    });
    let bb = client(&server);
    let pr = bb.pr_for_branch("feat").unwrap().unwrap();
    assert_eq!(pr.id, 8);
    assert_eq!(pr.state, PrState::Open);
}

/// A stranger's fork has a branch of the same name, and a branch may have pages of pull requests.
#[test]
fn a_branchs_pull_request_is_found_past_the_first_page_and_past_forks() {
    let of = |id, state, from: &str| {
        let repo = |name: &str| format!(r#""repository":{name},"branch""#);
        let there = repo(r#"{"full_name":"acme/widgets"}"#);
        let by = if id == 7 { "{me}" } else { "{bob}" };
        let mine = r#""uuid":"{me}"}},"#.replace("}}", "}");
        let json = pr_json(id, state, "feat", "main").replacen(&mine, &mine.replace("{me}", by), 1);
        let json = json.replace(r#""branch""#, &there);
        json.replacen(&there, &repo(from), 1)
    };
    let query = "state=OPEN&state=MERGED&state=DECLINED&state=SUPERSEDED&sort=-updated_on&pagelen=50&q=source.branch.name%3D%22feat%22&fields=%2Bvalues.participants%2C%2Bvalues.source.commit.date";
    let forks = [of(9, "OPEN", r#"{"full_name":"bob/widgets"}"#), of(8, "OPEN", "null")].join(",");
    for (more, found) in [(true, Some(7)), (false, None)] {
        let server = serve(|base| {
            let next = if more { format!(r#","next":"{base}{REPO}?page=2""#) } else { String::new() };
            let mine = of(7, "MERGED", r#"{"full_name":"Acme/widgets"}"#);
            vec![
                route("GET", "/user", 200, USER),
                route("GET", format!("{REPO}?{query}"), 200, format!(r#"{{"values":[{forks}]{next}}}"#)),
                route("GET", format!("{REPO}?page=2"), 200, format!(r#"{{"values":[{mine}]}}"#)),
            ]
        });
        let bb = client(&server);
        assert_eq!(bb.pr_for_branch("feat").unwrap().map(|p| p.id), found);
        assert_eq!(bb.prs_for_branches(&["feat"]).unwrap().get("feat").map(|p| p.id), found);
    }
}

/// What a page shows of pull request 7 at `abcdef123456`, and what it asks beyond the builds the host lists.
#[test]
fn a_page_asks_no_more_for_a_built_commit_and_lists_no_build_of_a_commit_before() {
    use murdock_core::forge::unbuilt::{Unbuilt, on_page};
    let head = "abcdef123456";
    let of = |name: &str, commit: &str| {
        format!(
            r#"{{"key":"{name}","name":"{name}","state":"SUCCESSFUL","updated_on":"2026-01-01"{commit}}}"#
        )
    };
    let on = |sha: &str| format!(r#","commit":{{"hash":"{sha}","type":"commit"}}"#);
    let whole = format!("{head}{}", "0".repeat(28));
    let (its, old) = (of("new", &on(&whole)), of("old", &on("111111111111")));
    let cases = [
        ("both", format!("{its},{old}"), "", vec!["new"], None, 0),
        ("before", old.clone(), "", vec![], Some(Unbuilt::Soon), 1),
        ("began since the list", old, its.as_str(), vec!["new"], None, 1),
        ("the host says no commit", of("old", ""), "", vec![], Some(Unbuilt::Soon), 1),
        ("none", String::new(), "", vec![], None, 0),
    ];
    for (what, listed, its, shown, unbuilt, more) in cases {
        let values = |all: &str| format!(r#"{{"values":[{all}]}}"#);
        let commit = format!("/repositories/acme/widgets/commit/{head}/statuses?pagelen=50");
        let server = serve(|_| {
            vec![
                route("GET", format!("{REPO}/7/statuses?pagelen=50"), 200, values(&listed)),
                route("GET", commit, 200, values(its)),
            ]
        });
        let host = client(&server);
        let pr = {
            let fake = murdock_core::forge::fake::FakeForge::new(ProviderKind::Bitbucket);
            murdock_core::forge::PullRequest {
                id: 7,
                ..fake.get_pr(fake.open_as("bo", "feat", "main")).unwrap()
            }
        };
        let (own, why) =
            on_page(None, &host, &pr, head, host.builds(7), || host.built_before(7, head)).unwrap();
        assert_eq!(own.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), shown, "{what}");
        assert_eq!(why, unbuilt, "{what}");
        assert_eq!(server.seen.lock().unwrap().len(), 1 + more, "{what}");
    }
    // Whoever shows them keeps what it had: no answer is not none.
    let server = serve(|_| {
        vec![route(
            "GET",
            format!("{REPO}/7/statuses?pagelen=50"),
            200,
            r#"{"values":[{"key":"old","state":"FAILED","commit":{"hash":"111111111111"}}]}"#,
        )]
    });
    let host = client(&server);
    let fake = murdock_core::forge::fake::FakeForge::new(ProviderKind::Bitbucket);
    let pr = fake.get_pr(fake.open_as("bo", "feat", "main")).unwrap();
    assert!(on_page(None, &host, &pr, head, host.builds(7), || Ok(false)).is_err());
}

#[test]
fn builds_are_the_prs_statuses_across_pages() {
    let page2 = format!("{REPO}/7/statuses?pagelen=50&page=2");
    let status = |key: &str, state: &str| {
        format!(
            r#"{{"key":"{key}","name":"{key} run","state":"{state}","url":"https://ci.example/{key}","updated_on":"2026-09-02T09:19:03+00:00"}}"#
        )
    };
    let server = serve(|base| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                format!("{REPO}/7/statuses?pagelen=50"),
                200,
                format!(r#"{{"values":[{}],"next":"{base}{page2}"}}"#, status("PIPELINE", "FAILED")),
            ),
            route("GET", &page2, 200, format!(r#"{{"values":[{}]}}"#, status("LINT", "SUCCESSFUL"))),
        ]
    });
    let bb = client(&server);

    let builds = bb.builds(7).unwrap();
    assert_eq!(builds.iter().map(|b| b.state).collect::<Vec<_>>(), [BuildState::Failed, BuildState::Passed]);
    assert_eq!(builds[0].url.as_deref(), Some("https://ci.example/PIPELINE"));
    server.find("GET", &format!("{REPO}/7/statuses?pagelen=50"));
}

#[test]
fn probe_signs_in_lists_workspaces_and_explains_failures() {
    use murdock_core::forge::probe::ProbeError;

    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "widgets".into() };
    // `Bitbucket::probe` only knows https hosts; run the same checks on a client pointed at
    // the test server.
    let probe = |server: &Server, token: &str, repo: Option<&RepoRef>| {
        let placeholder = RepoRef {
            provider: Some(ProviderKind::Bitbucket),
            workspace: String::new(),
            repo: String::new(),
        };
        Bitbucket::with_base_url(&server.base, repo.cloned().unwrap_or(placeholder), "me@example.com", token)
            .check(repo)
    };

    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", "/workspaces?pagelen=100", 200, r#"{"values":[{"slug":"acme"},{"slug":"other"}]}"#),
            route("GET", format!("{REPO}?pagelen=1"), 200, r#"{"values":[]}"#),
        ]
    });
    let id = probe(&server, "tok", Some(&repo)).unwrap();
    assert_eq!(id.name, "Me");
    assert_eq!(id.workspaces, vec!["acme", "other"]);
    assert!(server.find("GET", "/user").auth.is_some());

    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", "/workspaces?pagelen=100", 200, r#"{"values":[{"slug":"other"}]}"#),
        ]
    });
    assert_eq!(
        probe(&server, "tok", Some(&repo)).unwrap_err(),
        ProbeError::WorkspaceHidden { workspace: "acme".into(), visible: vec!["other".into()] }
    );

    // A scoped token without read:workspace 404s on /workspaces.
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                "/workspaces?pagelen=100",
                404,
                r#"{"type":"error","error":{"message":"Resource not found"}}"#,
            ),
            route("GET", format!("{REPO}?pagelen=1"), 200, r#"{"values":[]}"#),
        ]
    });
    let id = probe(&server, "tok", Some(&repo)).unwrap();
    assert_eq!(id.workspaces, vec!["acme"]);

    // Repository-scoped tokens can read PRs while Bitbucket forbids account and workspace
    // discovery. The known repository's PR list is the credential check in that case.
    let server = serve(|_| {
        vec![
            route(
                "GET",
                "/user",
                403,
                r#"{"type":"error","error":{"detail":{"granted":["pullrequest"],"required":["account"]}}}"#,
            ),
            route(
                "GET",
                "/workspaces?pagelen=100",
                403,
                r#"{"type":"error","error":{"detail":{"granted":["pullrequest"],"required":["workspace"]}}}"#,
            ),
            route("GET", format!("{REPO}?pagelen=1"), 200, r#"{"values":[]}"#),
        ]
    });
    let id = probe(&server, "tok", Some(&repo)).unwrap();
    assert_eq!(id.name, "me@example.com");
    assert_eq!(id.workspaces, vec!["acme"]);
    assert!(matches!(probe(&server, "tok", None), Err(ProbeError::MissingScopes { .. })));

    let server = serve(|_| {
        vec![route("GET", "/user", 401, r#"{"type":"error","error":{"message":"Bad credentials"}}"#)]
    });
    assert_eq!(probe(&server, "bad", None).unwrap_err(), ProbeError::Rejected);

    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                "/workspaces?pagelen=100",
                403,
                r#"{"type":"error","error":{"message":"Your credentials lack one or more required privilege scopes.","detail":{"granted":["account"],"required":["workspace"]}}}"#,
            ),
        ]
    });
    // The workspace list is one source among several, so its failure is reported, not fatal:
    // Bitbucket does not host that endpoint for an Atlassian API token at all.
    let id = probe(&server, "tok", None).unwrap();
    assert!(id.workspaces.is_empty());
    assert!(id.workspaces_note.unwrap().contains("`workspace` scope"), "the reason is kept");

    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", "/workspaces?pagelen=100", 200, r#"{"values":[{"slug":"acme"}]}"#),
            route(
                "GET",
                format!("{REPO}?pagelen=1"),
                404,
                r#"{"error":{"message":"Repository acme/widgets not found"}}"#,
            ),
        ]
    });
    assert_eq!(
        probe(&server, "tok", Some(&repo)).unwrap_err(),
        ProbeError::RepoHidden("acme/widgets".into())
    );
}

/// The timeout is what keeps a stalled host from holding a background thread — and behind it
/// every write in the app — for the life of the window (`docs/robustness.md`, S4).
#[test]
fn a_host_that_never_answers_is_given_up_on_within_the_budget() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // Accept and hold: a connection that opens and then says nothing.
    murdock_core::work::spawn("bitbucket_http", move || {
        let held: Vec<TcpStream> = listener.incoming().take(2).filter_map(Result::ok).collect();
        thread::sleep(Duration::from_secs(5));
        drop(held);
    });
    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "widgets".into() };
    let client = |total| {
        Bitbucket::with_base_url(&base, repo.clone(), "me@example.com", "tok").with_timeouts(Timeouts {
            connect: Duration::from_secs(1),
            total,
            retry_after: Duration::ZERO,
        })
    };
    let bb = client(Duration::from_millis(300));

    let start = Instant::now();
    let err = bb.get_pr(1).expect_err("nothing answers");
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "gave up after {took:?}, not within the budget");
    let msg = format!("{err:#}");
    assert!(msg.contains("no answer from the host in time"), "{msg}");

    // A picture on a page has less than that, asking again included.
    let bb = client(Duration::from_secs(30));
    let start = Instant::now();
    let at = "https://bitbucket.org/acme/widgets/downloads/a.png";
    assert!(bb.read_download(at, Duration::from_millis(300)).is_err());
    assert!(start.elapsed() < Duration::from_secs(2), "gave up after {:?}", start.elapsed());
}

#[test]
fn a_read_is_asked_once_more_after_a_5xx_and_a_write_never_is() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route_then(
                "GET",
                format!("{REPO}/3{DATED}"),
                &[(503, r#"{"error":{"message":"busy"}}"#), (200, &pr_json(3, "OPEN", "c", "main"))],
            ),
            route_then(
                "POST",
                format!("{REPO}/3/merge"),
                &[(503, r#"{"error":{"message":"busy"}}"#), (200, &pr_json(3, "MERGED", "c", "main"))],
            ),
        ]
    });
    let bb = client(&server).with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });

    let pr = bb.get_pr(3).expect("the second answer is the good one");
    assert_eq!(pr.id, 3);
    assert_eq!(server.find_all("GET", &format!("{REPO}/3{DATED}")).len(), 2, "one retry, not more");

    let err = bb.merge(3, &MergeRequest::default()).expect_err("a write takes the host's first answer");
    assert!(format!("{err:#}").contains("503"), "{err:#}");
    assert_eq!(
        server.find_all("POST", &format!("{REPO}/3/merge")).len(),
        1,
        "a retried merge is a second merge"
    );
}

/// The kind survives the trip through `anyhow`, so the app can tell a rejected token — fix it
/// in Settings — from a host that is down or slow.
#[test]
fn an_error_says_what_kind_it_is_after_being_flattened() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", format!("{REPO}/1{DATED}"), 401, r#"{"error":{"message":"bad token"}}"#),
            route("GET", format!("{REPO}/2{DATED}"), 403, r#"{"error":{"message":"no scope"}}"#),
            route("GET", format!("{REPO}/3{DATED}"), 404, "{}"),
        ]
    });
    let bb = client(&server).with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });
    let kind = |id| ErrorKind::of(&bb.get_pr(id).unwrap_err());
    assert_eq!(kind(1), ErrorKind::Auth);
    assert_eq!(kind(2), ErrorKind::Scope);
    assert_eq!(kind(3), ErrorKind::NotFound);
    assert!(ErrorKind::Auth.is_credentials() && !ErrorKind::Host.is_credentials());

    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "widgets".into() };
    let nobody = Bitbucket::with_base_url("http://127.0.0.1:9", repo, "me@example.com", "tok")
        .with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });
    assert_eq!(ErrorKind::of(&nobody.get_pr(1).unwrap_err()), ErrorKind::Network);
    assert_eq!(ErrorKind::of(&anyhow::anyhow!("git said no")), ErrorKind::Other);
}

/// The rest of the pull request group: reviewers rewritten whole through the one `PUT`, the
/// draft flag on the same call, a request for changes taken back, a thread resolved and
/// reopened, and a comment edited and deleted. Members come from the workspace,
/// bots left out, each with the handle a mention is written with.
#[test]
fn the_rest_of_the_pull_request_group_hits_its_endpoints() {
    let member = |uuid: &str, account: &str, name: &str, kind: &str| {
        format!(
            r#"{{"user":{{"uuid":"{uuid}","account_id":"{account}","display_name":"{name}","type":"{kind}"}}}}"#
        )
    };
    let with_reviewers = r#"{"id":7,"title":"t","state":"OPEN","draft":true,"source":{"branch":{"name":"feat"}},"destination":{"branch":{"name":"main"}},"reviewers":[{"uuid":"{t1}","display_name":"Teammate One"},{"uuid":"{me}","display_name":"Me"}]}"#.to_string();
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                "/workspaces/acme/members?pagelen=100",
                200,
                format!(
                    r#"{{"values":[{},{},{}]}}"#,
                    member("{me}", "1:me", "Me", "user"),
                    member("{t1}", "1:t1", "Teammate One", "user"),
                    member("{bot}", "1:bot", "Pipelines", "app_user")
                ),
            ),
            route("PUT", format!("{REPO}/7"), 200, with_reviewers),
            route("DELETE", format!("{REPO}/7/request-changes"), 204, ""),
            route("POST", format!("{REPO}/7/comments/501/resolve"), 200, "{}"),
            route("DELETE", format!("{REPO}/7/comments/501/resolve"), 204, ""),
            route(
                "PUT",
                format!("{REPO}/7/comments/501"),
                200,
                r#"{"id":501,"content":{"raw":"edited"},"user":{"uuid":"{me}"},"resolution":{"user":{"uuid":"{me}"}}}"#,
            ),
            route("DELETE", format!("{REPO}/7/comments/501"), 204, ""),
        ]
    });
    let bb = client(&server);

    let members = bb.members().unwrap();
    assert_eq!(
        members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["Me", "Teammate One"],
        "no bots"
    );
    assert_eq!(members[1].handle, "@{1:t1}", "a mention is the account id in braces");
    assert_eq!(members[1].id, "{t1}", "a reviewer is named by uuid");
    let named = |typed: &str| Member::named(&members, typed).iter().map(|m| m.id.clone()).collect::<Vec<_>>();
    assert_eq!(named("teammate"), [members[1].id.clone()]);
    assert_eq!(named("@{1:t1}"), [members[1].id.clone()], "the handle `murdock members` prints");
    assert!(!named("me").contains(&members[1].id));

    let pr = bb.set_reviewers(7, &["{t1}", "{me}"]).unwrap().pr;
    assert_eq!(
        pr.reviewers.iter().map(|r| r.id.as_deref()).collect::<Vec<_>>(),
        [Some("{t1}"), Some("{me}")]
    );
    assert!(pr.reviewer_is_me);
    assert_eq!(
        server.json("PUT", &format!("{REPO}/7"))["reviewers"],
        json!([{ "uuid": "{t1}" }, { "uuid": "{me}" }])
    );

    assert!(bb.set_draft(7, true).unwrap().draft);
    let puts = server.find_all("PUT", &format!("{REPO}/7"));
    assert_eq!(serde_json::from_str::<serde_json::Value>(&puts[1].body).unwrap(), json!({ "draft": true }));

    bb.unrequest_changes(7).unwrap();
    server.find("DELETE", &format!("{REPO}/7/request-changes"));

    bb.resolve_comment(7, 501, true).unwrap();
    bb.resolve_comment(7, 501, false).unwrap();
    server.find("POST", &format!("{REPO}/7/comments/501/resolve"));
    server.find("DELETE", &format!("{REPO}/7/comments/501/resolve"));
    let edited = bb.update_comment(7, 501, "edited").unwrap();
    assert_eq!((edited.body.as_str(), edited.resolved, edited.author_is_me), ("edited", true, true));
    assert_eq!(server.json("PUT", &format!("{REPO}/7/comments/501"))["content"]["raw"], "edited");
    bb.delete_comment(7, 501).unwrap();
    server.find("DELETE", &format!("{REPO}/7/comments/501"));
}

/// A merge the host queues answers 202 with a `Location`; the merged pull request is what the
/// poll hands back once the task is done, and the pull request is not re-read for it.
#[test]
fn a_queued_merge_is_polled_to_its_result() {
    let server = serve(|base| {
        vec![
            route("GET", "/user", 200, USER),
            route("POST", format!("{REPO}/3/merge"), 202, r#"{"task_status":"PENDING"}"#)
                .with_location(format!("{base}{REPO}/3/merge/task-status/42")),
            route_then(
                "GET",
                format!("{REPO}/3/merge/task-status/42"),
                &[
                    (200, r#"{"task_status":"PENDING"}"#),
                    (
                        200,
                        &format!(
                            r#"{{"task_status":"SUCCESS","merge_result":{}}}"#,
                            pr_json(3, "MERGED", "feat", "main")
                        ),
                    ),
                ],
            ),
        ]
    });
    let bb = client(&server).with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });
    let kept = MergeRequest { close_source_branch: false, kept: true, ..Default::default() };
    assert_eq!(bb.merge(3, &kept).unwrap(), MergeAnswer::Done);
    // Said, not left out: Bitbucket then goes by what the pull request was opened with.
    assert_eq!(server.json("POST", &format!("{REPO}/3/merge"))["close_source_branch"], false);
    assert_eq!(server.find_all("GET", &format!("{REPO}/3/merge/task-status/42")).len(), 2);
    assert!(server.find_all("GET", &format!("{REPO}/3{DATED}")).is_empty(), "the result came from the poll");
}

#[test]
fn a_failed_pipeline_reads_down_to_its_steps_and_failed_tests() {
    let pl = "/repositories/acme/widgets/pipelines";
    let pipeline =
        r#"{"uuid":"{p1}","build_number":482,"state":{"name":"COMPLETED","result":{"name":"FAILED"}}}"#;
    let server = serve(|_| {
        vec![
            // A link names the run by number, which the path does not take: the recent list does.
            route("GET", format!("{pl}/482"), 404, r#"{"error":{"message":"not found"}}"#),
            route(
                "GET",
                format!("{pl}/?sort=-created_on&pagelen=100"),
                200,
                format!(r#"{{"values":[{pipeline}]}}"#),
            ),
            route("GET", format!("{pl}/%7Bp1%7D"), 200, pipeline),
            route(
                "GET",
                format!("{pl}/%7Bp1%7D/steps/?pagelen=100"),
                200,
                r#"{"values":[
                  {"uuid":"{s1}","name":"lint","state":{"name":"COMPLETED","result":{"name":"SUCCESSFUL"}},"duration_in_seconds":12},
                  {"uuid":"{s2}","name":"test","state":{"name":"COMPLETED","result":{"name":"FAILED"}},"duration_in_seconds":95}]}"#,
            ),
            route(
                "GET",
                format!("{pl}/%7Bp1%7D/steps/%7Bs1%7D/test_reports/test_cases?pagelen=100"),
                404,
                "{}",
            ),
            route(
                "GET",
                format!("{pl}/%7Bp1%7D/steps/%7Bs2%7D/test_reports/test_cases?pagelen=100"),
                200,
                r#"{"values":[
                  {"uuid":"{c1}","name":"reads","fully_qualified_name":"cache.reads","status":"PASSED"},
                  {"uuid":"{c2}","name":"expires","fully_qualified_name":"cache.expires","status":"FAILED"}]}"#,
            ),
            route(
                "GET",
                format!("{pl}/%7Bp1%7D/steps/%7Bs2%7D/test_reports/test_cases/%7Bc2%7D/test_case_reasons"),
                200,
                r#"{"message":"expected 1, got 2","stack_trace":"at cache.rs:14"}"#,
            ),
            route("GET", format!("{pl}/%7Bp1%7D/steps/%7Bs2%7D/log"), 200, "running\nFAILED cache.expires"),
        ]
    });
    let bb = client(&server);
    let build = murdock_core::forge::Build {
        name: "Pipeline #482".into(),
        state: BuildState::Failed,
        url: Some("https://bitbucket.org/acme/widgets/pipelines/results/482".into()),
        description: None,
        updated_on: String::new(),
        links: Vec::new(),
        ran_on: None,
    };
    let id = bb.ci_run_of(&build).unwrap().expect("a pipeline of this repository");
    assert_eq!(id, "482");
    let run = bb.ci_run(&id).unwrap();
    assert_eq!(run.state, BuildState::Failed);
    assert_eq!(
        run.steps.iter().map(|s| (s.name.as_str(), s.state, s.seconds)).collect::<Vec<_>>(),
        [("lint", BuildState::Passed, Some(12)), ("test", BuildState::Failed, Some(95))]
    );
    let tests = bb.ci_tests(&id, None).unwrap();
    assert_eq!(tests.len(), 1);
    assert_eq!((tests[0].step.as_str(), tests[0].name.as_str()), ("test", "cache.expires"));
    assert_eq!(tests[0].message.as_deref(), Some("expected 1, got 2"));
    assert!(bb.ci_tests(&id, Some("lint")).unwrap().is_empty());
    assert_eq!(bb.ci_log(&run.id, &run.steps[1].id).unwrap(), "running\nFAILED cache.expires");
}

#[test]
fn what_a_merge_takes_is_read_from_the_pull_request_and_its_destination() {
    let checks = r#"{"values":[
        {"type":"git_mergeability_check","status":"PASSED","required":true,"blocking":false},
        {"type":"standard_merge_check","status":"FAILED","required":true,"blocking":true,
         "check":{"kind":"require_approvals_to_merge"},"requirement":{"minimum_approvals":2},"observed":{"approval_count":1}},
        {"type":"standard_merge_check","status":"FAILED","required":false,"blocking":false,
         "check":{"kind":"require_tasks_to_be_completed"}}]}"#;
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", format!("{REPO}/7{DATED}"), 200, pr_json(7, "OPEN", "feat", "release/2")),
            route("GET", format!("{REPO}/7/mergeability/checks"), 200, checks),
            route(
                "GET",
                "/repositories/acme/widgets/refs/branches/release%2F2",
                200,
                r#"{"name":"release/2","merge_strategies":["squash"],"default_merge_strategy":"squash"}"#,
            ),
        ]
    });
    let bb = client(&server);
    let rules = bb.merge_rules(&bb.get_pr(7).unwrap()).unwrap().unwrap();
    // A check the repository only warns with stops nothing.
    assert_eq!(rules.refusal().as_deref(), Some("Needs 2 approvals, has 1"));
    assert_eq!(rules.strategies, Some(vec![murdock_core::forge::MergeStrategy::Squash]));
}

#[test]
fn the_role_on_the_repository_says_who_may_edit_the_words_of_somebody_elses() {
    let role = "/user/workspaces/acme/permissions/repositories?q=repository.full_name%3D%22acme%2Fwidgets%22";
    let says = |said: &str| format!(r#"{{"values":[{{"permission":"{said}"}}]}}"#);
    for (status, body, expected) in [
        (200, says("admin"), Some(true)),
        (200, says("write"), Some(true)),
        (200, says("read"), Some(false)),
        (200, r#"{"values":[]}"#.into(), None),
        (403, "{}".into(), None),
    ] {
        for mine in [true, false] {
            let pr = pr_json(7, "OPEN", "feat", "main");
            let pr = if mine { pr } else { pr.replacen("{me}", "{bo}", 1) };
            let server = serve(|_| {
                vec![
                    route("GET", "/user", 200, USER),
                    route("GET", format!("{REPO}/7{DATED}"), 200, &pr),
                    route("GET", format!("{REPO}/7/mergeability/checks"), 200, r#"{"values":[]}"#),
                    route("GET", role, status, &body),
                ]
            });
            let bb = client(&server);
            let pr = bb.get_pr(7).unwrap();
            assert_eq!(pr.author_is_me, mine);
            for _ in 0..2 {
                let may = bb.merge_rules(&pr).unwrap().unwrap().may_edit;
                assert_eq!(may, if mine { Some(true) } else { expected }, "{status} {body}");
            }
            let asked = if mine { 0 } else { 1 + usize::from(expected != Some(true)) };
            assert_eq!(
                server.find_all("GET", role).len(),
                asked,
                "a right I was given since is seen: {body}"
            );
        }
    }
}

#[test]
fn a_new_text_is_all_that_bitbucket_is_sent() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("PUT", format!("{REPO}/7"), 200, pr_json(7, "OPEN", "feat", "main")),
        ]
    });
    let sent = |title, text| {
        client(&server).update_pr_text(7, title, text).unwrap();
        let last = server.find_all("PUT", &format!("{REPO}/7")).pop().unwrap();
        serde_json::from_str::<serde_json::Value>(&last.body).unwrap()
    };
    assert_eq!(sent(Some("New"), None), json!({"title": "New"}));
    assert_eq!(sent(None, Some("Why")), json!({"description": "Why"}));
}

/// A repository search is one page of one workspace, the query quoted as the host reads it, and
/// the next page is said and not read.
#[test]
fn a_repository_search_reads_one_page() {
    let path = "/repositories/acme?role=member&sort=-updated_on&pagelen=30";
    let found = r#"{"slug":"billing-web","name":"Billing web","links":{"clone":[{"name":"ssh","href":"git@h:acme/billing-web.git"}]}}"#;
    let server = serve(|base| {
        vec![
            route(
                "GET",
                format!("{path}&q=name%20~%20%22bi%5C%22ll%22"),
                200,
                format!(r#"{{"values":[{found}],"next":"{base}/repositories/acme?page=2"}}"#),
            ),
            route("GET", path, 200, r#"{"values":[]}"#),
        ]
    });
    let bb = client(&server);
    let (repos, more) = bb.search("acme", "bi\"ll", 30).unwrap();
    assert_eq!((repos[0].repo.full_name().as_str(), more), ("acme/billing-web", true));
    assert_eq!(repos[0].clone_url(), Some("git@h:acme/billing-web.git"));
    assert_eq!(bb.search("acme", "", 30).unwrap().0.len(), 0);
    assert_eq!(server.seen.lock().unwrap().len(), 2, "the second page is not read");
}

/// A write refused with a token that is refused too: the write and one look at who the token is.
#[test]
fn a_refused_bitbucket_write_asks_who_once() {
    let server = serve(|_| {
        vec![route("POST", format!("{REPO}/7/approve"), 401, "{}"), route("GET", "/user", 401, "{}")]
    });
    let e = murdock_core::work::on_smallest_stack(|| client(&server).approve(7, "abc").unwrap_err());
    assert!(e.downcast_ref::<murdock_http::ActionRefused>().is_none(), "{e:#}");
    assert_eq!(server.seen.lock().unwrap().len(), 2);
    // The look at who the token is, refused itself, asks nothing more.
    let raw = murdock_bitbucket::Client::with_base_url(&server.base, "me@example.com", "tok");
    murdock_core::work::on_smallest_stack(|| assert!(raw.user().is_err()));
    assert_eq!(server.seen.lock().unwrap().len(), 3);
}

/// A page goes into the repository's Downloads as a form, under a name of its pull request and
/// contents, and is read back from where the host sends the reader, which is not given the token.
#[test]
fn a_page_goes_into_downloads_and_is_read_back_without_the_token_where_it_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("Chart.html");
    std::fs::write(&page, "<h1>Chart</h1>").unwrap();
    let name = murdock_core::forge::downloads::name(Some(7), "Chart.html", b"<h1>Chart</h1>");
    let server = serve(|base| {
        vec![
            route("POST", "/repositories/acme/widgets/downloads", 201, ""),
            route("GET", format!("/repositories/acme/widgets/downloads/{name}"), 302, "")
                .with_location(format!("{base}/stored/{name}")),
            route("GET", format!("/stored/{name}"), 200, "<h1>Chart</h1>"),
            route("DELETE", format!("/repositories/acme/widgets/downloads/{name}"), 204, ""),
        ]
    });
    let bb = client(&server);
    let url = murdock_core::work::on_smallest_stack(|| bb.put_download(Some(7), &page).unwrap());
    assert_eq!(url, format!("https://bitbucket.org/acme/widgets/downloads/{name}"));
    {
        let seen = server.seen.lock().unwrap();
        assert!(seen[0].auth.as_deref().is_some_and(|a| a.starts_with("Basic ")));
        assert!(seen[0].body.contains(&format!("name=\"files\"; filename=\"{name}\"")), "{}", seen[0].body);
        assert!(seen[0].body.contains("<h1>Chart</h1>"));
    }
    let back = murdock_core::work::on_smallest_stack(|| bb.read_download(&url, SOON).unwrap());
    assert_eq!(back.as_deref(), Some(&b"<h1>Chart</h1>"[..]));
    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.last().unwrap().path, format!("/stored/{name}"));
    assert_eq!(seen.last().unwrap().auth, None, "the token stays with Bitbucket");
    drop(seen);
    assert_eq!(bb.read_download("https://bitbucket.org/acme/other/downloads/x.html", SOON).unwrap(), None);
    assert_eq!(bb.download_of(&url).as_deref(), Some(name.as_str()));
    murdock_core::work::on_smallest_stack(|| bb.delete_download(&name).unwrap());
    assert_eq!(server.seen.lock().unwrap().last().unwrap().method, "DELETE");
    assert!(bb.delete_download("../x").is_err(), "only a file name of Downloads is deleted");
}

/// The effective list takes in the project's. Bitbucket refuses the author among the reviewers, and
/// whoever asks leaves them out by this id.
#[test]
fn default_reviewers_are_the_effective_ones() {
    let one = |uuid: &str, name: &str, of: &str| {
        format!(
            r#"{{"type":"default_reviewer","reviewer_type":"{of}","user":{{"uuid":"{uuid}","account_id":"1:x","display_name":"{name}"}}}}"#
        )
    };
    let all = format!(
        r#"{{"values":[{},{}]}}"#,
        one("{me}", "Me", "repository"),
        one("{t2}", "Teammate Two", "project")
    );
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", "/repositories/acme/widgets/effective-default-reviewers?pagelen=100", 200, all),
        ]
    });
    let bb = client(&server);
    let people: Vec<_> = bb.default_reviewers().unwrap().into_iter().map(|m| (m.id, m.name)).collect();
    assert_eq!(people, [("{me}".into(), "Me".into()), ("{t2}".into(), "Teammate Two".to_string())]);
    assert_eq!(bb.my_id().as_deref(), Some("{me}"));
}

const MALFORMED: &str = r#"{"type":"error","error":{"fields":{"reviewers":["Malformed reviewers list"]},"message":"reviewers: Malformed reviewers list"}}"#;

fn asking(ids: &[&str]) -> String {
    let one = |id: &&str| format!(r#"{{"user":{{"display_name":"{id}","uuid":"{id}"}},"role":"REVIEWER"}}"#);
    let all: Vec<String> = ids.iter().map(one).collect();
    let pr = pr_json(7, "OPEN", "feat", "main");
    let (head, _) = pr.split_once(r#""participants""#).unwrap();
    format!(r#"{head}"participants":[{}]}}"#, all.join(","))
}

fn sent(server: &Server, method: &str, path: &str) -> Vec<Vec<String>> {
    let ids = |s: Seen| -> Vec<String> {
        let body: serde_json::Value = serde_json::from_str(&s.body).unwrap();
        let all = body["reviewers"].as_array().cloned().unwrap_or_default();
        all.iter().map(|r| r["uuid"].as_str().unwrap().into()).collect()
    };
    server.find_all(method, path).into_iter().map(ids).collect()
}

fn new_pr() -> CreatePr {
    CreatePr { title: "t".into(), ..opens("feat", "main") }
}

#[test]
fn reviewers_go_up_with_the_pull_request() {
    let server = serve(|_| {
        vec![route("GET", "/user", 200, USER), route("POST", REPO, 201, asking(&["{t1}", "{t2}"]))]
    });
    let asked = client(&server).open_pr(&new_pr(), &["{t1}", "{t2}"]).unwrap();
    assert!(asked.unasked.is_empty() && asked.pr.asks("{t1}") && asked.pr.asks("{t2}"));
    assert_eq!(sent(&server, "POST", REPO), [["{t1}", "{t2}"]]);
    assert!(sent(&server, "PUT", &format!("{REPO}/7")).is_empty());
}

/// It refuses the list for one of them, so nothing is open: it is opened without them, and each is
/// asked beside the ones it took.
#[test]
fn one_it_refuses_keeps_neither_the_pull_request_nor_the_others() {
    let at = format!("{REPO}/7");
    let server = serve(|_| {
        let (t1, all) = (asking(&["{t1}"]), asking(&["{t1}", "{t2}"]));
        vec![
            route("GET", "/user", 200, USER),
            route_then("POST", REPO, &[(400, MALFORMED), (201, &asking(&[]))]),
            route("GET", format!("{REPO}/7{DATED}"), 200, asking(&[])),
            route_then("PUT", &at, &[(400, MALFORMED), (200, &t1), (400, MALFORMED), (200, &all)]),
        ]
    });
    let asked = client(&server).open_pr(&new_pr(), &["{t1}", "{gone}", "{t2}"]).unwrap();
    assert!(asked.pr.asks("{t1}") && asked.pr.asks("{t2}"));
    let unasked: Vec<_> = asked.unasked.iter().map(|u| (u.id.as_str(), u.why.as_str())).collect();
    assert_eq!(unasked, [("{gone}", "their Bitbucket account is not active")]);
    assert_eq!(sent(&server, "POST", REPO), [vec!["{t1}", "{gone}", "{t2}"], vec![]]);
    let puts = [vec!["{t1}", "{gone}", "{t2}"], vec!["{t1}"], vec!["{t1}", "{gone}"], vec!["{t1}", "{t2}"]];
    assert_eq!(sent(&server, "PUT", &at), puts);
}

/// Nobody who is asked already is dropped on the way, and when one of those is the trouble it is not
/// said of the one who is being added.
#[test]
fn asking_one_more_never_drops_the_ones_it_has() {
    let at = format!("{REPO}/7");
    let with = |last: (u16, &str)| {
        serve(|_| {
            vec![
                route("GET", "/user", 200, USER),
                route("GET", format!("{REPO}/7{DATED}"), 200, asking(&["{t1}"])),
                route_then("PUT", &at, &[(400, MALFORMED), (400, MALFORMED), last]),
            ]
        })
    };
    let server = with((200, &asking(&["{t1}"])));
    let asked = client(&server).set_reviewers(7, &["{t1}", "{gone}"]).unwrap();
    assert!(asked.pr.asks("{t1}"));
    assert_eq!(asked.unasked.len(), 1);
    assert!(sent(&server, "PUT", &at).iter().all(|ids| ids.contains(&"{t1}".to_string())));

    let server = with((400, MALFORMED));
    let e = client(&server).set_reviewers(7, &["{t1}", "{t2}"]).unwrap_err().to_string();
    assert_eq!(e, "one who is asked already: their Bitbucket account is not active");
}

/// Where a person worked lately is one page of one workspace: the open and merged ones they opened.
#[test]
fn what_a_person_opened_in_a_workspace_is_one_page() {
    let path = "/workspaces/acme/pullrequests/%7Bme%7D?state=OPEN&state=MERGED&sort=-updated_on&pagelen=50&fields=values.id%2Cvalues.state%2Cvalues.updated_on%2Cvalues.destination.repository.full_name";
    let one = |state: &str, repo: &str| {
        format!(
            r#"{{"id":1,"state":"{state}","updated_on":"2026-12-21T09:00:00+00:00","destination":{{"repository":{{"full_name":"{repo}"}}}}}}"#
        )
    };
    let server = serve(|_| {
        let all = format!(r#"{{"values":[{},{}]}}"#, one("OPEN", "acme/api"), one("MERGED", "acme/web"));
        vec![route("GET", "/user", 200, r#"{"uuid":"{me}"}"#), route("GET", path, 200, all)]
    });
    let got = client(&server).touched("acme").unwrap();
    let said: Vec<_> = got.iter().map(|t| (t.repo.full_name(), t.state, t.mine)).collect();
    assert_eq!(said, [("acme/api".into(), PrState::Open, true), ("acme/web".into(), PrState::Merged, true)]);
}

/// Whether the plan has Downloads is asked by reading: one GET, and no POST.
#[test]
fn a_free_workspace_says_so_to_a_read_and_to_a_write() {
    const DOWNLOADS: &str = "/repositories/acme/widgets/downloads";
    let free = r#"{"type":"error","error":{"message":"A workspace on a Free plan does not support uploading or downloading files. Upgrade to a Standard or Premium plan"}}"#;
    let server = serve(|_| {
        vec![
            route_then("GET", format!("{DOWNLOADS}?pagelen=1"), &[(402, free), (200, r#"{"values":[]}"#)]),
            route("POST", DOWNLOADS, 402, free),
        ]
    });
    let bb = client(&server);
    assert_eq!(bb.has_downloads().unwrap(), Some(false));
    assert_eq!(bb.has_downloads().unwrap(), Some(true), "after the plan changed");
    assert!(server.find_all("POST", DOWNLOADS).is_empty());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.png");
    std::fs::write(&file, b"png").unwrap();
    let e = bb.put_download(None, &file).unwrap_err();
    assert!(murdock_core::forge::downloads::not_in_the_plan(&e), "{e:#}");
}

/// Only `RateLimited` pauses the connection.
#[test]
fn a_rate_limit_is_told_as_one_on_the_second_try_too() {
    let busy = (502, "{}");
    for answers in [vec![(429, "{}")], vec![busy, (429, "{}")]] {
        let server = serve(|_| vec![route_then("GET", format!("{REPO}/3{DATED}"), &answers)]);
        let bb =
            client(&server).with_timeouts(Timeouts { retry_after: Duration::ZERO, ..Timeouts::default() });
        let e = bb.get_pr(3).unwrap_err();
        assert!(e.chain().any(|c| c.is::<murdock_bitbucket::RateLimited>()), "{answers:?}: {e:#}");
        assert_eq!(server.find_all("GET", &format!("{REPO}/3{DATED}")).len(), answers.len());
    }
}

/// A clean-up deletes by this, so no answer is not an empty one.
#[test]
fn the_commits_of_a_pull_request_are_read_to_the_last_page() {
    let server = serve(|base| {
        let next = format!("{base}{REPO}/7/commits?page=2");
        vec![
            route(
                "GET",
                format!("{REPO}/7/commits?pagelen=100&fields=next,values.hash"),
                200,
                format!(r#"{{"values":[{{"hash":"aaaa"}}],"next":"{next}"}}"#),
            ),
            route("GET", format!("{REPO}/7/commits?page=2"), 200, r#"{"values":[{"hash":"bbbb"}]}"#),
        ]
    });
    assert_eq!(client(&server).commits_of(7).unwrap(), ["aaaa", "bbbb"]);
    assert!(client(&server).commits_of(8).is_err());
}
