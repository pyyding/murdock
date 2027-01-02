use murdock_bitbucket::testing::{route, route_then, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::fake::opens;
use murdock_core::forge::github::GitHub;
use murdock_core::forge::{
    BuildState, CommentOn, CreatePr, ErrorKind, Forge, InlineAnchor, Landed, MergeAnswer, MergeRequest,
    NewComment, NewReview, Posting, PrState, ProviderKind, Verdict, build_summary, rules,
};
use murdock_core::progress::Progress;

fn repo() -> RepoRef {
    RepoRef { provider: Some(ProviderKind::GitHub), workspace: "acme".into(), repo: "widgets".into() }
}

fn client(server: &murdock_bitbucket::testing::Server) -> GitHub {
    GitHub::with_base_url(&server.base, "https://github.com", repo(), "secret")
}

const PR: &str = r#"{"node_id":"P7","number":7,"title":"Fix widget","body":"Description","state":"open","draft":false,"user":{"login":"alice","avatar_url":"https://example.com/a"},"head":{"ref":"feature","sha":"abcd","repo":{"full_name":"contributor/widgets","clone_url":"https://github.com/contributor/widgets.git"}},"base":{"ref":"main"},"comments":1,"review_comments":1,"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-02T00:00:00Z","html_url":"https://github.com/acme/widgets/pull/7","requested_reviewers":[{"login":"bob"}]}"#;

/// The list was read before `/user`, and what was written stayed under the token: a new token did not find it.
#[test]
fn what_is_written_is_the_persons_whatever_was_read_first() {
    let folder = |token: &str, id: &str, list_first: bool| {
        let data = format!(r#"{{"data":{{"viewer":{{"login":"alice","name":"Alice"{id}}},"nodes":[]}}}}"#);
        let server = serve(move |_| {
            let pulls = "/repos/acme/widgets/pulls?state=open&per_page=100&page=1";
            vec![
                route("GET", pulls, 200, format!("[{PR}]")),
                route("POST", "/graphql", 200, data.clone()),
                route("GET", "/user", 200, r#"{"login":"alice","name":"Alice","id":42}"#),
            ]
        });
        let github = GitHub::with_base_url(&server.base, "https://github.com", repo(), token);
        if list_first {
            github.list_open_prs().unwrap();
        }
        let owner = github.owner();
        assert!(!owner.unnamed(), "kept under the token: {owner:?}");
        if list_first {
            let asked = server.json("POST", "/graphql")["query"].to_string();
            assert!(asked.contains("viewer { login name avatar_url: avatarUrl id: databaseId }"), "{asked}");
        }
        (owner.folder().to_string(), server.find_all("GET", "/user").len())
    };
    let (person, _) = folder("old", "", false);
    assert_eq!(folder("new", "", true), (person.clone(), 1), "it is asked where the list does not say");
    assert_eq!(folder("newer", r#","id":null"#, true), (person.clone(), 1));
    assert_eq!(folder("old", r#","id":42"#, true), (person, 0), "and only there");
}

#[test]
fn lists_and_reads_pull_requests_with_auth_and_review_state() {
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls?state=open&per_page=100&page=1", 200, format!("[{PR}]")),
            route(
                "POST",
                "/graphql",
                200,
                r#"{"data":{"viewer":{"login":"alice","name":"Alice"},"nodes":[{"id":"P7","reviews":{"pageInfo":{"hasNextPage":false},"nodes":[{"user":{"login":"bob"},"state":"APPROVED"}]}}]}}"#,
            ),
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route(
                "GET",
                "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1",
                200,
                r#"[{"id":8,"user":{"login":"bob"},"state":"APPROVED"}]"#,
            ),
            route("GET", "/user", 200, r#"{"login":"alice","name":"Alice"}"#),
        ]
    });
    let github = client(&server);
    let list = github.list_open_prs().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].source_branch, "feature");
    assert_eq!(server.seen.lock().unwrap().len(), 2, "cold list includes the viewer");
    use murdock_core::stack::{BranchState, of_pull_request};
    assert_eq!(
        of_pull_request(&list[0], "feature").state,
        BranchState::Open { approved: true, draft: false }
    );
    let pr = github.get_pr(7).unwrap();
    assert_eq!(pr.source_url.as_deref(), Some("https://github.com/contributor/widgets.git"));
    let me = github.signs_as().unwrap();
    assert_eq!(
        (me.name.as_str(), github.me().unwrap().name.as_str()),
        ("alice", "Alice"),
        "a comment has the login"
    );
    let nobody =
        murdock_core::forge::PullRequest { author_is_me: false, reviewers: Vec::new(), ..pr.clone() };
    assert_eq!(nobody.me(&[], Some(&me)).0, "alice", "known before the first comment of mine");
    assert_eq!(pr.state, PrState::Open);
    assert!(pr.author_is_me);
    assert_eq!(pr.approvals, 1);
    assert_eq!(list[0], pr);
    assert_eq!(pr.reviewers[0].name, "bob");
    assert_eq!(server.find("GET", "/repos/acme/widgets/pulls/7").auth.as_deref(), Some("Bearer secret"));
}

#[test]
fn comments_include_issue_and_inline_threads() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route(
                "GET",
                "/repos/acme/widgets/issues/7/comments?per_page=100&page=1",
                200,
                r#"[{"id":1,"body":"General","user":{"login":"bob"},"created_at":"2026-01-01"}]"#,
            ),
            route(
                "GET",
                "/repos/acme/widgets/pulls/7/comments?per_page=100&page=1",
                200,
                r#"[{"id":2,"body":"Line","user":{"login":"bob"},"path":"src/a.rs","line":4,"side":"RIGHT","created_at":"2026-01-02"},{"id":3,"body":"Reply","user":{"login":"alice"},"in_reply_to_id":2,"created_at":"2026-01-03"}]"#,
            ),
            route(
                "GET",
                "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1",
                200,
                r#"[{"id":8,"user":{"login":"bo"},"state":"APPROVED","body":"Ship it","submitted_at":"2026-01-01T00:00:09Z"},
                    {"id":9,"user":{"login":"bo"},"state":"COMMENTED","body":"","submitted_at":"2026-01-01T00:00:09Z"},
                    {"id":10,"user":{"login":"alice"},"state":"PENDING","body":"not yet"}]"#,
            ),
            route(
                "POST",
                "/graphql",
                200,
                r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"id":"T1","isResolved":true,"comments":{"nodes":[{"databaseId":2},{"databaseId":3}]}}]}}}}}"#,
            ),
        ]
    });
    let mut comments = client(&server).comments(7).unwrap();
    let whole: Vec<_> = comments.extract_if(.., |c| c.body == "Ship it").collect();
    assert_eq!((whole.len(), whole[0].id, &whole[0].inline), (1, 8, &None));
    assert_eq!(comments.len(), 3);
    assert_eq!(comments[1].inline, Some(InlineAnchor::line("src/a.rs", Some(4), None)));
    assert_eq!(comments[2].inline, comments[1].inline);
    assert!(comments[2].author_is_me);
    // Resolution comes from GraphQL's review threads, not the REST comments.
    assert!(!comments[0].resolved);
    assert!(comments[1].resolved && comments[2].resolved);
}

#[test]
fn repository_discovery_reads_private_repositories() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("GET", "/user/orgs?per_page=100&page=1", 200, r#"[{"login":"acme"}]"#),
            route(
                "GET",
                "/user/repos?affiliation=owner,collaborator,organization_member&per_page=100&page=1",
                200,
                r#"[{"name":"widgets","owner":{"login":"acme","avatar_url":"https://example.com/acme"},"ssh_url":"git@github.com:acme/widgets.git","clone_url":"https://github.com/acme/widgets.git"},{"name":"other","owner":{"login":"someone"}}]"#,
            ),
        ]
    });
    let github = client(&server);
    assert_eq!(github.workspaces().unwrap(), vec!["acme", "alice"]);
    let repos = github.repositories("acme").unwrap();
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].clone_url(), Some("git@github.com:acme/widgets.git"));
}

#[test]
fn rejected_token_is_classified_as_credentials() {
    let server =
        serve(|_| vec![route("GET", "/repos/acme/widgets/pulls/7", 401, r#"{"message":"Bad credentials"}"#)]);
    let error = client(&server).get_pr(7).unwrap_err();
    assert_eq!(ErrorKind::of(&error), ErrorKind::Auth);
}

fn node(id: u64, state: &str, cross: bool) -> String {
    let (merged, by) = (state == "MERGED", if id == 6 { "bob" } else { "alice" });
    format!(
        r#"{{"number":{id},"title":"t","state":"{state}","merged":{merged},"mergedAt":"2026-01-03T00:00:00Z",
        "headRefName":"feature","headRefOid":"abcd","baseRefName":"main","isCrossRepository":{cross},
        "headRepository":{{"url":"https://github.com/renamed/widgets"}},"author":{{"login":"{by}"}}}}"#
    )
}

/// A fork's branch of the same name is another branch, also one in the same organisation.
#[test]
fn a_branchs_pull_request_is_found_behind_the_newer_ones_of_forks() {
    let rest = |id: u64, state: &str, from: &str| {
        PR.replace("contributor/widgets", from).replace("\"number\":7", &format!("\"number\":{id}")).replace(
            "\"state\":\"open\"",
            &format!("\"state\":\"{state}\",\"merged_at\":\"2026-01-03T00:00:00Z\""),
        )
    };
    let of = |state: &str| {
        format!(
            "/repos/acme/widgets/pulls?state={state}&head=acme%3Afeature&sort=updated&direction=desc&per_page=100&page=1"
        )
    };
    let look = |nodes: Vec<String>, more: bool, open: Vec<String>, closed: Vec<String>| {
        let server = serve(move |_| {
            let page = format!(r#"{{"pageInfo":{{"hasNextPage":{more}}},"nodes":[{}]}}"#, nodes.join(","));
            let mut all = vec![
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("POST", "/graphql", 200, format!(r#"{{"data":{{"repository":{{"b0":{page}}}}}}}"#)),
                route("GET", of("open"), 200, format!("[{}]", open.join(","))),
                route("GET", of("closed"), 200, format!("[{}]", closed.join(","))),
            ];
            for id in 1..9 {
                let at = format!("/repos/acme/widgets/pulls/{id}/reviews?per_page=100&page=1");
                all.push(route("GET", at, 200, "[]"));
            }
            all
        });
        let github = client(&server);
        let many = github.prs_for_branches(&["feature"]).unwrap().remove("feature").map(|p| p.id);
        (many, github.pr_for_branch("feature").unwrap().map(|p| p.id))
    };
    let fork = || node(6, "OPEN", true);
    let theirs = rest(6, "open", "acme/widgets-too").replace("alice", "bob");
    let mine = rest(7, "closed", "Acme/widgets");
    let none = Vec::new;
    let merged = || vec![mine.clone()];
    assert_eq!(
        look(vec![fork(), node(7, "MERGED", false)], false, vec![theirs.clone()], merged()),
        (Some(7), Some(7))
    );
    assert_eq!(look(vec![fork()], false, vec![theirs.clone()], none()), (None, None), "a stranger's");
    assert_eq!(
        look(vec![node(7, "OPEN", true)], false, none(), none()),
        (Some(7), Some(7)),
        "a fork of mine"
    );
    assert_eq!(look(vec![fork(); 5], true, vec![theirs], merged()), (Some(7), Some(7)));
    let old = rest(3, "open", "acme/widgets").replace(",\"merged_at\":\"2026-01-03T00:00:00Z\"", "");
    assert_eq!(look(vec![node(7, "MERGED", false); 5], true, vec![old], merged()), (Some(3), Some(3)));
}

#[test]
fn writes_use_githubs_pull_request_endpoints() {
    let merged =
        PR.replace("\"state\":\"open\"", "\"state\":\"closed\",\"merged_at\":\"2026-01-03T00:00:00Z\"");
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("POST", "/repos/acme/widgets/pulls", 201, PR),
            route("POST", "/repos/acme/widgets/pulls/7/reviews", 200, r#"{"id":8}"#),
            route("PUT", "/repos/acme/widgets/pulls/7/merge", 200, r#"{"merged":true}"#),
            route("GET", "/repos/acme/widgets/pulls/7", 200, merged),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
        ]
    });
    let github = client(&server);
    let created = github
        .create_pr(&CreatePr {
            source_branch: "feature".into(),
            destination_branch: "main".into(),
            title: "Fix widget".into(),
            description: "Description".into(),
            draft: true,
            stays: false,
        })
        .unwrap();
    assert_eq!(created.id, 7);
    assert_eq!(server.json("POST", "/repos/acme/widgets/pulls")["draft"], true);
    github.approve(7, "abcd").unwrap();
    assert_eq!(server.json("POST", "/repos/acme/widgets/pulls/7/reviews")["commit_id"], "abcd");
    assert_eq!(server.json("POST", "/repos/acme/widgets/pulls/7/reviews")["event"], "APPROVE");
    let merged = github.merge(7, &MergeRequest { head: Some("abc".into()), ..Default::default() }).unwrap();
    assert_eq!(merged, MergeAnswer::Done);
    assert_eq!(server.json("PUT", "/repos/acme/widgets/pulls/7/merge")["merge_method"], "squash");
    assert_eq!(server.json("PUT", "/repos/acme/widgets/pulls/7/merge")["sha"], "abc");
}

/// Comments on lines, the summary and the verdict are one review on GitHub, and one notification.
#[test]
fn a_review_is_one_request() {
    let head = "abcd0123abcd0123";
    let pr = PR.replace("\"abcd\"", &format!("\"{head}\""));
    let reviews = "/repos/acme/widgets/pulls/7/reviews";
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, pr.clone()),
            route("POST", reviews, 200, r#"{"id":8}"#),
        ]
    });
    let line = NewComment {
        inline: Some(InlineAnchor::line("src/a.rs", Some(4), None)),
        head: Some(head.into()),
        ..NewComment::general("Why?")
    };
    let mut heard = Vec::new();
    let mut send = |summary, verdict: Verdict| {
        let review =
            NewReview { comments: std::slice::from_ref(&line), summary, verdict: Some((verdict, head)) };
        let mut landed = |what: Landed| {
            heard.push(matches!(what, Landed::Verdict));
            Ok(())
        };
        client(&server).submit_review(7, &review, &mut landed).unwrap();
        server.json("POST", reviews)
    };
    let sent = send(Some("Fine"), Verdict::Approve);
    assert_eq!(
        (&sent["event"], &sent["body"], &sent["commit_id"]),
        (&"APPROVE".into(), &"Fine".into(), &head.into())
    );
    assert_eq!(sent["comments"].as_array().unwrap().len(), 1);
    assert_eq!(heard, [false, false, true]);
}

/// Only comments on lines hold threads on GitHub, and what a review says is never deleted.
#[test]
fn what_a_review_says_is_answered_on_the_change_and_not_deleted() {
    let (said, line) =
        ("/repos/acme/widgets/pulls/7/reviews/8", "/repos/acme/widgets/pulls/7/comments/9/replies");
    let server = serve(|_| {
        vec![
            route("GET", said, 200, r#"{"id":8,"body":"Fine"}"#),
            route("POST", "/repos/acme/widgets/issues/7/comments", 201, r#"{"id":10,"body":"Thanks"}"#),
            route("POST", line, 404, "{}"),
        ]
    });
    let gh = client(&server);
    let there = gh.comment(Posting::for_a_test(), 7, "Thanks", &CommentOn::Reply(8)).unwrap();
    assert_eq!((there.id, there.parent), (10, None));
    assert!(gh.delete_comment(7, 8).unwrap_err().to_string().contains("not deleted"));
    // A line's comment that is gone is no reason to say it somewhere else.
    gh.comment(Posting::for_a_test(), 7, "Thanks", &CommentOn::Reply(9)).unwrap_err();
}

/// The address of a comment does not say whose it is, so one of another pull request would be written over.
#[test]
fn a_comment_of_another_pull_request_is_not_edited() {
    let (line, talk) = ("/repos/acme/widgets/pulls/comments", "/repos/acme/widgets/issues/comments");
    let says = |id: u64, of: &str| format!(r#"{{"id":{id},"body":"Old",{of}}}"#);
    let on = |n: u64| format!(r#""pull_request_url":"https://api.github.com/repos/acme/widgets/pulls/{n}""#);
    let at = |n: u64| format!(r#""issue_url":"https://api.github.com/repos/acme/widgets/issues/{n}""#);
    let server = serve(move |_| {
        vec![
            route("GET", format!("{line}/1"), 200, says(1, &on(7))),
            route("PATCH", format!("{line}/1"), 200, says(1, &on(7))),
            route("GET", format!("{line}/2"), 200, says(2, &on(8))),
            route("GET", format!("{line}/3"), 404, "{}"),
            route("GET", format!("{talk}/3"), 200, says(3, &at(7))),
            route("PATCH", format!("{talk}/3"), 200, says(3, &at(7))),
            route("GET", format!("{line}/4"), 404, "{}"),
            route("GET", format!("{talk}/4"), 200, says(4, &at(77))),
            route("GET", format!("{line}/5"), 404, "{}"),
            route("GET", format!("{talk}/5"), 404, "{}"),
            route("PUT", "/repos/acme/widgets/pulls/7/reviews/5", 200, says(5, r#""state":"COMMENTED""#)),
        ]
    });
    let gh = client(&server);
    for id in [1, 3, 5] {
        assert_eq!(gh.update_comment(7, id, "New").unwrap().id, id);
    }
    for id in [2, 4] {
        assert!(gh.update_comment(7, id, "New").unwrap_err().to_string().contains("not on #7"), "{id}");
    }
}

/// #7 before and after its merge, from `head`.
fn merging(head: Option<&str>) -> (String, String) {
    let mut pr: serde_json::Value = serde_json::from_str(PR).unwrap();
    pr["head"]["repo"] = head.map_or(serde_json::Value::Null, |n| serde_json::json!({ "full_name": n }));
    pr["base"]["repo"] = serde_json::json!({ "full_name": "acme/widgets", "node_id": "R_1" });
    pr["head"]["sha"] = "a".repeat(40).into();
    let open = pr.to_string();
    (pr["state"], pr["merged_at"]) = ("closed".into(), "2026-10-22T20:27:03Z".into());
    (open, pr.to_string())
}

const INTO_FEATURE: &str = "/repos/acme/widgets/pulls?state=open&base=feature&per_page=10";

/// GitHub leaves deleting the branch to whoever merges. A fork's is not in this repository, where
/// the same name can be somebody's work.
#[test]
fn a_merge_deletes_only_a_branch_of_this_repository() {
    for (head, ours) in [(Some("acme/widgets"), true), (Some("ann/widgets"), false), (None, false)] {
        let (open, merged) = merging(head);
        let server = serve(|_| {
            vec![
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("PUT", "/repos/acme/widgets/pulls/7/merge", 200, r#"{"merged":true}"#),
                route_then(
                    "GET",
                    "/repos/acme/widgets/pulls/7",
                    &[(200, &open), (200, &open), (200, &merged)],
                ),
                route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
                route("GET", INTO_FEATURE, 200, "[]"),
                route("POST", "/graphql", 200, r#"{"data":{"updateRefs":{"clientMutationId":null}}}"#),
            ]
        });
        let request = MergeRequest { head: Some("a".repeat(40)), ..Default::default() };
        rules::merge_into(&client(&server), 7, "main", &request).one().unwrap();
        assert_eq!(!server.find_all("POST", "/graphql").is_empty(), ours, "{head:?}");
    }
}

/// A merge that keeps its branch asks GitHub to delete nothing, and whether GitHub deletes it by a setting of its own is
/// read as GitHub says it: no answer is not a no.
#[test]
fn a_kept_branch_is_not_deleted_and_githubs_own_setting_is_read() {
    let (open, merged) = merging(Some("acme/widgets"));
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("PUT", "/repos/acme/widgets/pulls/7/merge", 200, r#"{"merged":true}"#),
            route_then("GET", "/repos/acme/widgets/pulls/7", &[(200, &open), (200, &open), (200, &merged)]),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
        ]
    });
    let request = MergeRequest {
        head: Some("a".repeat(40)),
        close_source_branch: false,
        kept: true,
        ..Default::default()
    };
    rules::merge_into(&client(&server), 7, "main", &request).one().unwrap();
    assert!(server.find_all("POST", "/graphql").is_empty(), "nothing is deleted");

    for (answer, says) in [
        (r#"{"data":{"repository":{"deleteBranchOnMerge":true}}}"#, Some(true)),
        (r#"{"data":{"repository":{"deleteBranchOnMerge":false}}}"#, Some(false)),
        (r#"{"data":{"repository":null}}"#, None),
        (r#"{"data":null,"errors":[{"message":"not for this token"}]}"#, None),
    ] {
        let server = serve(|_| vec![route("POST", "/graphql", 200, answer)]);
        assert_eq!(client(&server).deletes_merged_itself().ok(), says, "{answer}");
    }
}

/// A branch that is not deleted is said to stay, and one that GitHub deleted itself as it merged is not. One that an
/// open pull request goes to, or whose are not read, is not asked for.
#[test]
fn a_branch_is_said_to_stay_only_where_it_does() {
    let above = r#"[{"number":8}]"#;
    for (into, left, says) in [
        ((200, "[]"), 200, Some("no such ref")),
        ((200, "[]"), 404, None),
        ((200, above), 200, Some("#8 goes to it")),
        ((500, "{}"), 200, Some("500")),
    ] {
        let (open, merged) = merging(Some("acme/widgets"));
        let at = "/repos/acme/widgets/git/ref/heads/feature";
        let server = serve(|_| {
            vec![
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("PUT", "/repos/acme/widgets/pulls/7/merge", 200, r#"{"merged":true}"#),
                route_then(
                    "GET",
                    "/repos/acme/widgets/pulls/7",
                    &[(200, &open), (200, &open), (200, &merged)],
                ),
                route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
                route("GET", INTO_FEATURE, into.0, into.1),
                route("POST", "/graphql", 200, r#"{"data":null,"errors":[{"message":"no such ref"}]}"#),
                route("GET", at, left, "{}"),
            ]
        });
        let progress = Progress::planned(vec!["merge".into()]);
        let shown = progress.attach();
        let step = murdock_core::progress::step("merge");
        let request = MergeRequest { head: Some("a".repeat(40)), ..Default::default() };
        rules::merge_into(&client(&server), 7, "main", &request).one().unwrap();
        step.done();
        drop(shown);
        let note = progress.snapshot().1.iter().find_map(|s| s.note.clone()).unwrap_or_default();
        assert_eq!(note.contains("feature stays on GitHub"), says.is_some(), "{note}");
        assert!(says.is_none_or(|says| note.contains(says)), "{note}");
        let asked = server.find_all("POST", "/graphql").iter().any(|r| r.body.contains("updateRefs"));
        assert_eq!(asked, into == (200, "[]"), "{note}");
    }
}

/// Somebody pushes to a branch after its merge and before it is deleted. The delete names the commit that merged,
/// so GitHub refuses it at any other, one pull request or a stack. A refused delete takes nothing back.
#[test]
fn a_merge_deletes_a_branch_only_at_the_commit_that_merged() {
    let (six, seven) = ("a".repeat(40), "b".repeat(40));
    for (stack, answer) in [
        (false, r#"{"data":{"updateRefs":{"clientMutationId":null}}}"#),
        (true, r#"{"data":{"updateRefs":{"clientMutationId":null}}}"#),
        (true, r#"{"data":null,"errors":[{"message":"the ref is at another commit"}]}"#),
    ] {
        let at = |raw: String, sha: &str| {
            let mut raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
            raw["head"]["sha"] = sha.into();
            for end in ["head", "base"] {
                raw[end]["repo"] = serde_json::json!({"full_name": "acme/widgets", "node_id": "R_1"});
            }
            raw.to_string()
        };
        let group = stack.then_some(22);
        let open = at(stack_pr(7, "b7", if stack { "b6" } else { "main" }, group), &seven);
        let then = if stack {
            merged_pr(7, "b6", "main", 2, &seven)
        } else {
            merged_pr(7, "main", "main", 1, &seven)
        };
        let then = at(then, &seven);
        let none = |of: &str| format!("/repos/acme/widgets/pulls?state=open&base={of}&per_page=10");
        let reviews = |id: u64| format!("/repos/acme/widgets/pulls/{id}/reviews?per_page=100&page=1");
        let mut held = members("main", &[6, 7]);
        (held[0]["head"]["sha"], held[1]["head"]["sha"]) = (six.clone().into(), seven.clone().into());
        let server = serve(|_| {
            vec![
                route_then("GET", "/repos/acme/widgets/pulls/7", &[(200, &open), (200, &open), (200, &then)]),
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("GET", reviews(6), 200, "[]"),
                route("GET", reviews(7), 200, "[]"),
                route("GET", none("b6"), 200, "[]"),
                route("GET", none("b7"), 200, "[]"),
                route("GET", "/repos/acme/widgets/git/ref/heads/b6", 200, "{}"),
                route("GET", "/repos/acme/widgets/git/ref/heads/b7", 200, "{}"),
                route(
                    "GET",
                    "/repos/acme/widgets/pulls/6",
                    200,
                    at(merged_pr(6, "main", "main", 1, &six), &six),
                ),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_listing("main", held.clone())),
                route("PUT", "/repos/acme/widgets/pulls/7/merge", 200, r#"{"merged":true}"#),
                route("PUT", "/repos/acme/widgets/pulls/7/merge-async", 200, r#"{"status":"merged"}"#),
                route("DELETE", "/repos/acme/widgets/git/refs/heads/b6", 204, ""),
                route("DELETE", "/repos/acme/widgets/git/refs/heads/b7", 204, ""),
                route("POST", "/graphql", 200, answer),
            ]
        });
        let request =
            MergeRequest { head: Some(seven.clone()), close_source_branch: true, ..Default::default() };
        let named = [(6, Some(six.as_str())), (7, Some(seven.as_str()))];
        let named = if stack { &named[..] } else { &named[1..] };
        let merged = rules::merge_stack(&client(&server), named, "main", &request);
        assert_eq!(merged.landed().len(), named.len(), "{merged:?}");
        let seen = server.seen.lock().unwrap();
        assert!(seen.iter().all(|r| r.method != "DELETE"), "a delete by the name alone takes the new commit");
        let mut gone: Vec<(String, String, String)> = Vec::new();
        for sent in seen.iter().filter(|r| r.method == "POST") {
            let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
            assert_eq!(body["variables"]["repository"], "R_1");
            for one in body["variables"]["refs"].as_array().unwrap() {
                let text = |of: &str| one[of].as_str().unwrap().to_string();
                gone.push((text("name"), text("beforeOid"), text("afterOid")));
            }
        }
        gone.sort();
        let of = |b: &str, at: &str| (format!("refs/heads/{b}"), at.to_string(), "0".repeat(40));
        let want = if stack { vec![of("b6", &six), of("b7", &seven)] } else { vec![of("b7", &seven)] };
        assert_eq!(gone, want, "stack {stack}");
    }
}

#[test]
fn repository_directory_includes_all_pages_and_collaborator_owners() {
    let first = serde_json::Value::Array(
        (0..100)
            .map(|i| {
                serde_json::json!({
                    "name": format!("repo-{i}"), "owner": { "login": "acme" },
                })
            })
            .collect(),
    )
    .to_string();
    let server = serve(|_| {
        vec![
            route(
                "GET",
                "/user/repos?affiliation=owner,collaborator,organization_member&per_page=100&page=1",
                200,
                first,
            ),
            route(
                "GET",
                "/user/repos?affiliation=owner,collaborator,organization_member&per_page=100&page=2",
                200,
                r#"[{"name":"shared","owner":{"login":"outside-org"},"ssh_url":"git@github.com:outside-org/shared.git"}]"#,
            ),
        ]
    });
    let repos = client(&server).all_repositories().unwrap();
    assert_eq!(repos.len(), 101);
    assert_eq!(repos[100].repo.full_name(), "outside-org/shared");
    assert_eq!(repos[100].clone_url(), Some("git@github.com:outside-org/shared.git"));
}

#[test]
fn a_deployment_is_a_build_row_linking_its_environment() {
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/commits/abcd/status", 200, r#"{"statuses":[]}"#),
            route(
                "GET",
                "/repos/acme/widgets/commits/abcd/check-runs?per_page=100",
                200,
                r#"{"check_runs":[]}"#,
            ),
            route(
                "GET",
                "/repos/acme/widgets/deployments?sha=abcd&per_page=20",
                200,
                r#"[{"id":9,"environment":"preview"},{"id":8,"environment":"preview"},{"id":5,"environment":"old"}]"#,
            ),
            route(
                "GET",
                "/repos/acme/widgets/deployments/9/statuses?per_page=1",
                200,
                r#"[{"state":"success","environment_url":"https://pr-7.example.dev","log_url":"https://ci/9","updated_at":"2026-01-03T00:00:00Z"}]"#,
            ),
            route(
                "GET",
                "/repos/acme/widgets/deployments/5/statuses?per_page=1",
                200,
                r#"[{"state":"inactive"}]"#,
            ),
        ]
    });
    let builds = client(&server).builds(7).unwrap();
    assert_eq!(builds.len(), 1, "newest per environment, superseded ones left out: {builds:?}");
    assert_eq!(builds[0].name, "Deploy · preview");
    assert_eq!(builds[0].url.as_deref(), Some("https://ci/9"));
    assert_eq!(builds[0].links[0].url, "https://pr-7.example.dev");
}

/// The pull request is at `abcd`, whose build passed; `beef` is another commit of it.
#[test]
fn the_builds_of_a_commit_are_its_own_and_not_the_heads() {
    let server = serve(|_| {
        let of = |sha: &str, runs: &str| {
            let at = format!("/repos/acme/widgets/commits/{sha}");
            vec![
                route("GET", format!("{at}/status"), 200, r#"{"statuses":[]}"#),
                route("GET", format!("{at}/check-runs?per_page=100"), 200, runs),
                route("GET", format!("/repos/acme/widgets/deployments?sha={sha}&per_page=20"), 200, "[]"),
            ]
        };
        let ran = |how: &str| {
            format!(r#"{{"check_runs":[{{"name":"test","status":"completed","conclusion":"{how}"}}]}}"#)
        };
        let mut routes = vec![route("GET", "/repos/acme/widgets/pulls/7", 200, PR)];
        routes.extend(of("abcd", &ran("success")));
        routes.extend(of("beef", &ran("failure")));
        routes.extend(of("cafe", r#"{"check_runs":[]}"#));
        routes
    });
    let of = |sha| build_summary(&client(&server).commit_builds(7, sha).unwrap()).map(|(_, state)| state);
    assert_eq!(of("abcd"), Some(BuildState::Passed));
    assert_eq!(of("beef"), Some(BuildState::Failed));
    assert_eq!(of("cafe"), None, "none has begun");
}

/// Whether a commit before the head was built: one still in the list, or one that a push went over. One question.
#[test]
fn a_build_of_a_commit_before_is_found_in_the_list_and_under_a_force_push() {
    let ran = |oid: &str, built: bool| match built {
        true => format!(r#"{{"oid":"{oid}","statusCheckRollup":{{"contexts":{{"nodes":[null]}}}}}}"#),
        false => format!(r#"{{"oid":"{oid}","statusCheckRollup":null}}"#),
    };
    for (listed, pushed_over, before) in [
        (vec![ran("beef", false)], vec![], false),
        // The head's own says nothing of the ones before.
        (vec![ran("beef", true)], vec![], false),
        (vec![ran("abcd", true), ran("beef", false)], vec![], true),
        (vec![ran("beef", false)], vec![ran("abcd", true)], true),
        (vec![ran("beef", false)], vec![ran("abcd", false)], false),
    ] {
        let list = |all: &[String], key: &str| {
            all.iter().map(|c| format!(r#"{{"{key}":{c}}}"#)).collect::<Vec<_>>().join(",")
        };
        let says = format!(
            r#"{{"data":{{"repository":{{"pullRequest":{{"commits":{{"nodes":[{}]}},"timelineItems":{{"nodes":[{}]}}}}}}}}}}"#,
            list(&listed, "commit"),
            list(&pushed_over, "beforeCommit")
        );
        let server = serve(move |_| vec![route("POST", "/graphql", 200, says.clone())]);
        assert_eq!(client(&server).built_before(7, "beef").unwrap(), before, "{listed:?} {pushed_over:?}");
    }
    let server = serve(|_| vec![route("POST", "/graphql", 200, r#"{"data":{"repository":null}}"#)]);
    assert!(client(&server).built_before(7, "beef").is_err(), "no answer is not a no");
    let refused = r#"{"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{"oid":"abcd","statusCheckRollup":null}}]},"timelineItems":{"nodes":[]}}}},"errors":[{"type":"FORBIDDEN","message":"Resource not accessible by personal access token"}]}"#;
    let server = serve(move |_| vec![route("POST", "/graphql", 200, refused)]);
    assert!(client(&server).built_before(7, "beef").is_err(), "nor is one that may not be read");
}

#[test]
fn builds_without_deployment_access_still_read() {
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/commits/abcd/status", 200, r#"{"statuses":[]}"#),
            route(
                "GET",
                "/repos/acme/widgets/commits/abcd/check-runs?per_page=100",
                200,
                r#"{"check_runs":[{"name":"test","status":"completed","conclusion":"success"}]}"#,
            ),
            route("GET", "/repos/acme/widgets/deployments?sha=abcd&per_page=20", 403, r#"{"message":"no"}"#),
        ]
    });
    let builds = client(&server).builds(7).unwrap();
    assert_eq!(builds.len(), 1);
    assert!(builds[0].links.is_empty());
}

#[test]
fn an_actions_run_reads_its_jobs_with_their_time_and_failure_annotations() {
    let r = "/repos/acme/widgets";
    let jobs = r#"{"jobs":[
      {"id":11,"name":"lint","status":"completed","conclusion":"success","started_at":"2026-01-01T00:00:00Z","completed_at":"2026-01-01T00:00:09Z"},
      {"id":12,"name":"test","status":"completed","conclusion":"failure","started_at":"2026-01-01T00:00:00Z","completed_at":"2026-01-01T00:02:05Z"},
      {"id":13,"name":"deploy","status":"completed","conclusion":"skipped"},
      {"id":14,"name":"hint","status":"completed","conclusion":"neutral"}]}"#;
    let server = serve(|_| {
        vec![
            route(
                "GET",
                format!("{r}/actions/runs/91"),
                200,
                r#"{"name":"CI","status":"completed","conclusion":"failure"}"#,
            ),
            route("GET", format!("{r}/actions/runs/91/jobs?per_page=100&page=1"), 200, jobs),
            route("GET", format!("{r}/check-runs/11/annotations?per_page=100"), 200, "[]"),
            route("GET", format!("{r}/check-runs/13/annotations?per_page=100"), 200, "[]"),
            route("GET", format!("{r}/check-runs/14/annotations?per_page=100"), 200, "[]"),
            route(
                "GET",
                format!("{r}/check-runs/12/annotations?per_page=100"),
                200,
                r#"[{"path":"src/cache.rs","start_line":14,"annotation_level":"failure","title":"cache::expires","message":"left: 2\nright: 1"},
                    {"path":".github","start_line":0,"annotation_level":"warning","title":"Node 20","message":"deprecated"}]"#,
            ),
        ]
    });
    let gh = client(&server);
    let build = murdock_core::forge::Build {
        name: "CI".into(),
        state: murdock_core::forge::BuildState::Failed,
        url: Some("https://github.com/acme/widgets/actions/runs/91/job/12".into()),
        description: None,
        updated_on: String::new(),
        links: Vec::new(),
        ran_on: None,
    };
    let id = gh.ci_run_of(&build).unwrap().expect("an Actions run");
    let run = gh.ci_run(&id).unwrap();
    assert_eq!(run.steps.iter().map(|s| s.seconds).collect::<Vec<_>>(), [Some(9), Some(125), None, None]);
    use murdock_core::forge::BuildState::{Failed, Passed};
    let states: Vec<_> = run.steps.iter().map(|s| s.state).collect();
    assert_eq!(states, [Passed, Failed, Passed, Passed], "a job left out did not fail");
    let tests = gh.ci_tests(&id, None).unwrap();
    assert_eq!(tests.len(), 1, "only failures: {tests:?}");
    assert_eq!(tests[0].name, "cache::expires");
    assert_eq!(tests[0].at.as_deref(), Some("src/cache.rs:14"));
    assert_eq!(tests[0].step, "test");
}

#[test]
fn a_run_of_many_jobs_is_read_to_its_last() {
    let at = "/repos/acme/widgets/actions/runs/91";
    let page = |from: usize, to: usize| {
        let job = |i| format!(r#"{{"id":{i},"name":"j{i}","status":"completed","conclusion":"failure"}}"#);
        format!(r#"{{"total_count":130,"jobs":[{}]}}"#, (from..to).map(job).collect::<Vec<_>>().join(","))
    };
    let server = serve(|_| {
        vec![
            route("GET", at, 200, r#"{"name":"CI","status":"completed","conclusion":"failure"}"#),
            route("GET", format!("{at}/jobs"), 200, page(0, 30)),
            route("GET", format!("{at}/jobs?per_page=100&page=1"), 200, page(0, 100)),
            route("GET", format!("{at}/jobs?per_page=100&page=2"), 200, page(100, 130)),
        ]
    });
    let steps = client(&server).ci_run("91").unwrap().steps;
    assert_eq!(steps.len(), 130);
    assert_eq!(steps[129].name, "j129");
}

#[test]
fn a_log_github_does_not_give_is_a_refusal_and_not_the_log() {
    let at = "/repos/acme/widgets/actions/jobs/12/logs";
    for (status, kind) in [(404, ErrorKind::NotFound), (410, ErrorKind::Host), (403, ErrorKind::Scope)] {
        let server = serve(|_| vec![route("GET", at, status, r#"{"message":"Not here"}"#)]);
        let e = client(&server).ci_log("91", "12").unwrap_err();
        assert_eq!(ErrorKind::of(&e), kind);
        assert!(format!("{e:#}").contains("Not here"), "{e:#}");
    }
    let server = serve(|_| vec![route("GET", at, 200, "ran\nfailed")]);
    assert_eq!(client(&server).ci_log("91", "12").unwrap(), "ran\nfailed");
}

#[test]
fn a_token_without_checks_says_why_it_reads_no_tests() {
    let r = "/repos/acme/widgets";
    let server = serve(|_| {
        vec![
            route(
                "GET",
                format!("{r}/actions/runs/91/jobs?per_page=100&page=1"),
                200,
                r#"{"jobs":[{"id":12,"name":"test"}]}"#,
            ),
            route(
                "GET",
                format!("{r}/check-runs/12/annotations?per_page=100"),
                403,
                r#"{"message":"Resource not accessible"}"#,
            ),
        ]
    });
    let e = client(&server).ci_tests("91", None).unwrap_err();
    assert!(format!("{e:#}").contains("Checks: Read"), "{e:#}");
}

fn ruled(pull: &str, rules: &str, runs: &str) -> murdock_core::forge::rules::MergeRules {
    let data = format!(
        r#"{{"data":{{"repository":{{"squashMergeAllowed":true,"mergeCommitAllowed":true,"rebaseMergeAllowed":true,"pullRequest":{{{pull}}}}}}},"errors":[{{"message":"Resource not accessible by personal access token"}}]}}"#
    );
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
            route("POST", "/graphql", 200, &data),
            route("GET", "/repos/acme/widgets/rules/branches/main", 200, rules),
            route("GET", "/repos/acme/widgets/commits/abcd/check-runs?per_page=100", 200, runs),
            route("GET", "/repos/acme/widgets/commits/abcd/status", 200, "{}"),
        ]
    });
    let github = client(&server);
    github.merge_rules(&github.get_pr(7).unwrap()).unwrap().unwrap()
}

#[test]
fn github_says_whether_i_may_edit_the_words_with_the_rules() {
    let of = |said: &str| ruled(&format!(r#""state":"OPEN"{said}"#), "[]", "{}").may_edit;
    assert_eq!(of(r#","viewerCanUpdate":true"#), Some(true));
    assert_eq!(of(r#","viewerCanUpdate":false"#), Some(false));
    assert_eq!((of(""), of(r#","viewerCanUpdate":null"#)), (None, None));
}

#[test]
fn a_new_text_is_all_that_github_is_sent() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("PATCH", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
        ]
    });
    let sent = |title, text| {
        client(&server).update_pr_text(7, title, text).unwrap();
        let last = server.find_all("PATCH", "/repos/acme/widgets/pulls/7").pop().unwrap();
        serde_json::from_str::<serde_json::Value>(&last.body).unwrap()
    };
    assert_eq!(sent(Some("New"), None), serde_json::json!({"title": "New"}));
    assert_eq!(sent(None, Some("Why")), serde_json::json!({"body": "Why"}));
}

#[test]
fn a_rulesets_requirements_are_what_a_merge_takes() {
    let rules = ruled(
        r#""state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","mergeStateStatus":"BLOCKED","reviewDecision":"REVIEW_REQUIRED","commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"nodes":[null]}}}}]}"#,
        r#"[{"type":"pull_request","parameters":{"required_approving_review_count":1,"allowed_merge_methods":["squash","rebase"]}},{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"test"},{"context":"deploy"}]}}]"#,
        r#"{"check_runs":[{"name":"test","status":"completed","conclusion":"failure"},{"name":"lint","status":"completed","conclusion":"failure"}]}"#,
    );
    // The token was not shown what ran, so the builds are listed; `lint` is not required.
    assert_eq!(
        rules.refusal().as_deref(),
        Some("Needs 1 approval, has 0. A required build has not passed: test")
    );
    use murdock_core::forge::MergeStrategy::{Rebase, Squash};
    assert_eq!(rules.strategies, Some(vec![Squash, Rebase]));
}

#[test]
fn a_draft_is_refused_though_the_host_calls_it_unstable() {
    let rules = ruled(
        r#""state":"OPEN","isDraft":true,"mergeable":"MERGEABLE","mergeStateStatus":"UNSTABLE","reviewDecision":null"#,
        "[]",
        "{}",
    );
    assert_eq!(rules.refusal().as_deref(), Some("It is a draft"));
}

#[test]
fn a_required_build_the_token_cannot_see_is_not_called_unfinished() {
    let pull = |state: &str| {
        format!(
            r#""state":"OPEN","mergeable":"MERGEABLE","mergeStateStatus":"{state}","commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"contexts":{{"nodes":[null]}}}}}}}}]}}"#
        )
    };
    let asks =
        r#"[{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"test"}]}}]"#;
    let runs = r#"{"check_runs":[{"name":"CI","status":"completed","conclusion":"success"}]}"#;
    let says = "Required builds could not be read: test";
    assert_eq!(ruled(&pull("BLOCKED"), asks, runs).refusal().as_deref(), Some(says));
    let clean = ruled(&pull("CLEAN"), asks, runs);
    assert_eq!((clean.refusal(), clean.warnings().collect()), (None, vec![says.to_string()]));
}

#[test]
fn nobody_goes_over_a_draft() {
    let admin = |more: &str| {
        let pull = format!(
            r#""state":"OPEN","mergeable":"MERGEABLE","mergeStateStatus":"BLOCKED","reviewDecision":"REVIEW_REQUIRED","viewerCanMergeAsAdmin":true{more}"#
        );
        let rules = ruled(&pull, "[]", "{}");
        (rules.over().is_some(), rules.stops().is_some())
    };
    assert_eq!(admin(""), (true, false));
    assert_eq!(admin(r#","isDraft":true"#), (false, true));
}

#[test]
fn a_pull_request_the_host_would_not_show_is_not_called_closed() {
    let data =
        r#"{"data":{"repository":{"pullRequest":null}},"errors":[{"message":"Resource not accessible"}]}"#;
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
            route("POST", "/graphql", 200, data),
            route("GET", "/repos/acme/widgets/rules/branches/main", 200, "[]"),
        ]
    });
    let github = client(&server);
    assert_eq!(github.merge_rules(&github.get_pr(7).unwrap()).unwrap(), None);
}

const OPEN_LIST: &str = "/repos/acme/widgets/pulls?state=open&per_page=100&page=1";
const FILTER_LIST: &str =
    "/repos/acme/widgets/pulls?state=all&sort=updated&direction=desc&per_page=100&page=1";

#[test]
fn a_page_of_approvals_costs_one_more_request() {
    use serde_json::{Value, json};
    let mut list = vec![];
    let mut nodes = vec![];
    for i in 1..=99 {
        let mut row: Value = serde_json::from_str(PR).unwrap();
        row["number"] = json!(i);
        row["node_id"] = json!(format!("P{i}"));
        row["requested_reviewers"] = json!([]);
        list.push(row);
        let login = if i % 2 == 0 { "bob" } else { "me" };
        nodes.push(json!({"id":format!("P{i}"),"reviews":{"pageInfo":{"hasNextPage":false},"nodes":[{"state":"APPROVED","user":{"login":login}}]}}));
    }
    nodes.rotate_left(1);
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"me"}"#),
            route("GET", OPEN_LIST, 200, json!(list).to_string()),
            route("GET", FILTER_LIST, 200, json!(list).to_string()),
            route("POST", "/graphql", 200, json!({"data":{"nodes":nodes}}).to_string()),
        ]
    });
    let github = client(&server);
    github.warm();
    let count = || server.seen.lock().unwrap().len();
    let start = count();
    let open = github.list_open_prs().unwrap();
    let middle = count();
    let filtered = github.list_prs(&Default::default(), 100).unwrap();
    let end = count();
    assert_eq!(open.len(), 99);
    assert_eq!(open, filtered);
    for pr in open {
        assert_eq!(pr.approvals, 1);
        assert_eq!(pr.approved_by_me(), pr.id % 2 == 1);
        assert!(!pr.partial);
    }
    assert_eq!((middle - start, end - middle), (2, 2));
    let body: Value = serde_json::from_str(&server.find("POST", "/graphql").body).unwrap();
    assert_eq!(body["variables"]["ids"].as_array().unwrap().len(), 99);
    assert!(body["query"].as_str().unwrap().contains("latestOpinionatedReviews"));
}

#[test]
fn missing_and_truncated_reviews_are_unknown_but_an_empty_answer_is_complete() {
    let list = r#"[{"node_id":"a","number":1},{"node_id":"b","number":2},{"node_id":"c","number":3},{"node_id":"d","number":4}]"#;
    let data = r#"{"errors":[{"message":"one inaccessible row"}],"data":{"viewer":{"login":"me"},"nodes":[
        null,
        {"id":"b","reviews":{"pageInfo":{"hasNextPage":true},"nodes":[]}},
        {"id":"c","reviews":{"pageInfo":{"hasNextPage":false},"nodes":[]}},
        {"id":"d","reviews":{"pageInfo":{"hasNextPage":false},"nodes":[{"state":"CHANGES_REQUESTED","user":{"login":"me"}}]}}
    ]}}"#;
    let server = serve(|_| vec![route("GET", OPEN_LIST, 200, list), route("POST", "/graphql", 200, data)]);
    let rows = client(&server).list_open_prs().unwrap();
    assert_eq!(rows.iter().map(|r| r.partial).collect::<Vec<_>>(), [true, true, false, false]);
    assert!(rows[3].reviewers[0].changes_requested && rows[3].reviewers[0].is_me);
    assert_eq!(server.seen.lock().unwrap().len(), 2);
}

#[test]
fn only_a_permanent_refusal_stops_the_next_batch_for_that_token() {
    for (status, body, expected) in [
        (403, "forbidden", 1),
        (403, "rate limit exceeded", 2),
        (503, "unavailable", 2),
        (200, r#"{"errors":[{"extensions":{"code":"undefinedField"}}]}"#, 1),
        (200, r#"{"errors":[{"type":"RATE_LIMITED"}]}"#, 2),
    ] {
        let server = serve(|_| {
            vec![
                route("GET", OPEN_LIST, 200, format!("[{PR}]")),
                route("GET", "/user", 200, r#"{"login":"me"}"#),
                route("POST", "/graphql", status, body),
            ]
        });
        for _ in 0..2 {
            assert!(client(&server).list_open_prs().unwrap()[0].partial);
        }
        let other = GitHub::with_base_url(&server.base, "https://github.com", repo(), "other");
        assert!(other.list_open_prs().unwrap()[0].partial);
        assert_eq!(server.find_all("POST", "/graphql").len(), expected + 1, "{body}");
    }
}

/// A search looks under the account's owners. With none known it fails rather than offer everybody's
/// repositories, and an account read whole in one page is not searched at all.
#[test]
fn a_repository_search_never_runs_over_everybody() {
    const OWN: &str =
        "/user/repos?affiliation=owner,collaborator,organization_member&sort=updated&per_page=100";
    let repo = |n: &str| format!(r#"{{"name":"{n}","owner":{{"login":"acme"}}}}"#);
    let server = serve(|_| vec![route("GET", OWN, 403, "{}")]);
    let refused = client(&server).search("bill", &[], || anyhow::bail!("no owners"), 30);
    assert!(refused.is_err());
    assert_eq!(server.seen.lock().unwrap().len(), 1);

    let server = serve(|_| {
        vec![
            route("GET", OWN, 403, "{}"),
            route(
                "GET",
                "/search/repositories?q=bill%20in%3Aname%20fork%3Atrue%20user%3Aacme&sort=updated&per_page=30",
                200,
                format!(r#"{{"total_count":1,"items":[{}]}}"#, repo("billing")),
            ),
        ]
    });
    let (found, more) = client(&server).search("bill", &[], || Ok(vec!["acme".into()]), 30).unwrap();
    assert_eq!((found[0].repo.full_name().as_str(), more), ("acme/billing", false));

    let server = serve(|_| vec![route("GET", OWN, 200, format!("[{},{}]", repo("web"), repo("billing")))]);
    let (found, _) = client(&server).search("bill", &[], || unreachable!(), 30).unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn artifacts_are_read_newest_per_name_written_by_name_and_deleted() {
    use murdock_core::forge::artifacts::{Kind, NewArtifact};
    let server = serve(|_| {
        vec![
            route(
                "GET",
                "/repos/acme/widgets/pulls/7/artifacts?commit_oid=all&per_page=100&page=1",
                200,
                r#"[{"id":1,"number":1,"name":"Perf report","type":"generic","body":"old","creator":{"login":"alice"},"updated_by_actor":null,"commit_oid":"aaa","created_at":"2026-12-15T10:00:00Z","updated_at":"2026-12-15T10:00:00Z"},
                    {"id":1,"number":1,"name":"Perf report","type":"generic","body":"new","creator":{"login":"alice"},"updated_by_actor":{"login":"bob"},"commit_oid":"bbb","created_at":"2026-12-15T10:00:00Z","updated_at":"2026-12-16T10:00:00Z"},
                    {"id":2,"number":2,"name":"UI","type":"embedded_html","body":"<p>hi</p>","creator":{"login":"alice"},"updated_by_actor":null,"commit_oid":null,"created_at":"2026-12-16T09:00:00Z","updated_at":"2026-12-16T09:00:00Z"}]"#,
            ),
            route(
                "PUT",
                "/repos/acme/widgets/pulls/7/artifacts/Perf%20report",
                200,
                r#"{"id":1,"number":1,"name":"Perf report","type":"generic","body":"newer","creator":{"login":"alice"},"updated_by_actor":{"login":"alice"},"commit_oid":"ccc","created_at":"2026-12-15T10:00:00Z","updated_at":"2026-12-16T11:00:00Z"}"#,
            ),
            route("DELETE", "/repos/acme/widgets/pulls/7/artifacts/UI", 204, ""),
        ]
    });
    let github = client(&server);
    assert!(github.native_artifacts());
    let all = github.artifacts(7).unwrap();
    assert_eq!(all.len(), 2, "one per name");
    assert_eq!(
        (all[0].body.as_str(), all[0].author.as_str(), all[0].commit.as_deref()),
        ("new", "bob", Some("bbb"))
    );
    assert_eq!((all[1].kind, all[1].commit.as_deref()), (Kind::Html, None));
    let put = github
        .put_artifact(
            7,
            &NewArtifact {
                name: "Perf report".into(),
                kind: Kind::Markdown,
                body: "newer".into(),
                commit: Some("ccc".into()),
            },
        )
        .unwrap();
    assert_eq!((put.body.as_str(), put.commit.as_deref()), ("newer", Some("ccc")));
    let sent: serde_json::Value =
        serde_json::from_str(&server.find("PUT", "/repos/acme/widgets/pulls/7/artifacts/Perf%20report").body)
            .unwrap();
    assert_eq!(sent, serde_json::json!({"type": "generic", "body": "newer", "commit_oid": "ccc"}));
    github.delete_artifact(7, "UI").unwrap();
    assert_eq!(
        server.find("DELETE", "/repos/acme/widgets/pulls/7/artifacts/UI").auth.as_deref(),
        Some("Bearer secret")
    );
}

/// GitHub asks the code owners of a new pull request by itself, so the ones asked here are added and
/// nobody is taken off.
#[test]
fn reviewers_are_added_to_the_ones_github_asks_itself() {
    let server = serve(|_| {
        vec![
            route("POST", "/repos/acme/widgets/pulls", 201, PR),
            route("POST", "/repos/acme/widgets/pulls/7/requested_reviewers", 201, PR),
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
        ]
    });
    let new = CreatePr { title: "t".into(), ..opens("feature", "main") };
    client(&server).open_pr(&new, &["cat"]).unwrap();
    let sent = server.json("POST", "/repos/acme/widgets/pulls/7/requested_reviewers");
    assert_eq!(sent, serde_json::json!({ "reviewers": ["cat"] }));
    assert!(server.find_all("DELETE", "/repos/acme/widgets/pulls/7/requested_reviewers").is_empty());
}

fn stack_pr(id: u64, branch: &str, into: &str, group: Option<u64>) -> String {
    let mut raw: serde_json::Value = serde_json::from_str(PR).unwrap();
    raw["number"] = id.into();
    raw["head"]["ref"] = branch.into();
    raw["base"]["ref"] = into.into();
    if let Some(n) = group {
        raw["stack"] = serde_json::json!({"number": n});
    }
    raw.to_string()
}

/// A stack as GitHub answers it: each member on the branch of the one before it, the first on `base`.
fn members(base: &str, open: &[u64]) -> Vec<serde_json::Value> {
    let mut under = base.to_string();
    let mut all = Vec::new();
    for n in open {
        let branch = format!("b{n}");
        all.push(serde_json::json!({
            "number": n, "state": "open", "head": {"ref": branch}, "base": {"ref": under}
        }));
        under = branch;
    }
    all
}

fn stack_listing(base: &str, members: Vec<serde_json::Value>) -> String {
    serde_json::json!({"base": {"ref": base}, "pull_requests": members}).to_string()
}

fn stack_of(base: &str, open: &[u64]) -> String {
    stack_listing(base, members(base, open))
}

/// The `stack` a pull request carries, open or merged: where the stack lands and its place in it.
fn in_stack(raw: &str, base: &str, position: u64, size: u64) -> String {
    let mut raw: serde_json::Value = serde_json::from_str(raw).unwrap();
    raw["stack"] = serde_json::json!({
        "base": {"ref": base, "sha": null}, "id": 2453091, "number": 22, "position": position, "size": size
    });
    raw.to_string()
}

/// `id` as GitHub shows it once its stack merged into `base`, at the commit `sha`. Taken from what
/// GitHub answers for a stack of two it merged (github/gh-stack #578 and #579, stack 580, read
/// 2026-12-19; the branches renamed, links in `docs/hosts.md`): closed and `merged`, no merge commit
/// named, and its own base still the branch `under` it. Only `stack.base` says where it landed.
fn merged_pr(id: u64, under: &str, base: &str, position: u64, sha: &str) -> String {
    let mut raw: serde_json::Value =
        serde_json::from_str(&in_stack(&stack_pr(id, &format!("b{id}"), under, None), base, position, 3))
            .unwrap();
    raw["state"] = "closed".into();
    raw["merged"] = true.into();
    raw["merged_at"] = "2026-10-22T20:27:03Z".into();
    raw["merge_commit_sha"] = serde_json::Value::Null;
    raw["mergeable"] = serde_json::Value::Null;
    raw["mergeable_state"] = "unknown".into();
    raw["head"]["sha"] = sha.into();
    raw.to_string()
}

/// The stack itself once all of it merged: not open, every member closed, bottom first.
fn merged_stack(base: &str, ids: &[u64]) -> String {
    let mut all = members(base, ids);
    for one in &mut all {
        one["state"] = "closed".into();
        one["merged_at"] = "2026-10-22T20:27:03Z".into();
    }
    serde_json::json!({"id": 2453091, "number": 22, "base": {"ref": base}, "open": false, "pull_requests": all})
        .to_string()
}

fn named(ids: &[u64]) -> Vec<(u64, Option<&'static str>)> {
    ids.iter().map(|id| (*id, None)).collect()
}

fn refused(merge: rules::Merge) -> String {
    match merge {
        rules::Merge::Refused { why, .. } => format!("{why:#}"),
        other => panic!("not refused: {other:?}"),
    }
}

fn not_known(merge: rules::Merge) -> String {
    match merge {
        rules::Merge::Unknown { asked, .. } => asked.says(""),
        other => panic!("known: {other:?}"),
    }
}

/// What GitHub holds, what the plan asks for, and what the refusal must name.
#[test]
fn github_never_receives_a_merge_for_a_different_group_or_base() {
    for (group, held, ids, base, says) in [
        (None, vec![], vec![6, 7], "main", "no matching stack for #6 and #7 into main"),
        (None, vec![], vec![7], "test", "#7 now targets main instead of test"),
        (
            Some(22),
            vec![6, 7],
            vec![7],
            "main",
            "would merge #6 and #7 into main. The plan merges #7 into main",
        ),
        (Some(22), vec![6, 7], vec![6, 7], "test", "into main. The plan merges #6 and #7 into test"),
        (Some(22), vec![5, 6, 7], vec![6, 7], "test", "would merge #5, #6 and #7 into main"),
    ] {
        let server = serve(|_| {
            // The pull request's own base is never the stack's: only the stack says where it lands.
            let into = if group.is_some() { "feat" } else { "main" };
            vec![
                route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "feature", into, group)),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &held)),
            ]
        });
        let err = refused(rules::merge_stack(&client(&server), &named(&ids), base, &MergeRequest::default()));
        assert!(err.contains(says), "{err}");
        assert_eq!(err.contains("gh stack unstack 22"), group.is_some(), "{err}");
        assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"));
    }
}

/// What the plan named is held to GitHub's last answer before the merge goes: where it lands, which ones, and each at
/// the commit that was read, a draft or not. GitHub is sent the top commit alone, so nothing else would notice.
#[test]
fn github_never_receives_a_merge_of_what_changed_by_the_last_read() {
    let (six, seven) = ("a".repeat(40), "b".repeat(40));
    let listing = |base: &str, change: &dyn Fn(&mut Vec<serde_json::Value>)| {
        let mut held = members(base, &[6, 7]);
        (held[0]["head"]["sha"], held[1]["head"]["sha"]) = (six.clone().into(), seven.clone().into());
        change(&mut held);
        stack_listing(base, held)
    };
    let planned = listing("main", &|_| {});
    for (then, says) in [
        (listing("test", &|_| {}), "would merge #6 and #7 into test"),
        (listing("main", &|m| m[0]["head"]["sha"] = "c".repeat(40).into()), "#6 is at cccccccccccc now"),
        (listing("main", &|m| m[0]["draft"] = true.into()), "#6 is a draft"),
        (
            listing("main", &|m| {
                m[0]["head"].as_object_mut().unwrap().remove("sha");
            }),
            "GitHub does not say which commit #6 is at",
        ),
        (listing("main", &|m| m[0]["state"] = "closed".into()), "would merge #7 into main"),
    ] {
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets/pulls/7", 200, {
                    let mut raw: serde_json::Value =
                        serde_json::from_str(&stack_pr(7, "b7", "b6", Some(22))).unwrap();
                    raw["head"]["sha"] = seven.clone().into();
                    raw.to_string()
                }),
                route_then("GET", "/repos/acme/widgets/stacks/22", &[(200, &planned), (200, &then)]),
                route("PUT", "/repos/acme/widgets/pulls/7/merge-async", 200, r#"{"status":"enqueued"}"#),
            ]
        });
        let plan = [(6, Some(six.as_str())), (7, Some(seven.as_str()))];
        let request = MergeRequest { head: Some(seven.clone()), ..Default::default() };
        let why = refused(rules::merge_stack(&client(&server), &plan, "main", &request));
        assert!(why.contains(says), "{says}: {why}");
        assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"), "{says}");
    }
    // One alone, which goes by its own page.
    let one = stack_pr(7, "b7", "main", None).replace("\"sha\":\"abcd\"", "\"sha\":\"abcdabcdabcd\"");
    for (from, to, says) in [
        ("\"ref\":\"main\"", "\"ref\":\"release\"", "#7 now targets release instead of main"),
        ("\"draft\":false", "\"draft\":true", "#7 is a draft"),
        ("\"state\":\"open\"", "\"state\":\"closed\"", "#7 is no longer open"),
        ("abcdabcdabcd", "eeeeeeeeeeee", "#7 is at eeeeeeeeeeee now"),
    ] {
        let then = one.replace(from, to);
        assert_ne!(then, one, "{from}");
        let server = serve(|_| {
            vec![
                route_then("GET", "/repos/acme/widgets/pulls/7", &[(200, &one), (200, &then)]),
                route("PUT", "/repos/acme/widgets/pulls/7/merge", 200, r#"{"merged":true}"#),
            ]
        });
        let request = MergeRequest { head: Some("abcdabcdabcd".into()), ..Default::default() };
        let why = refused(rules::merge_into(&client(&server), 7, "main", &request));
        assert!(why.contains(says), "{says}: {why}");
        assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"), "{says}");
    }
}

#[test]
fn the_selected_prefix_can_merge_with_an_open_request_above_it() {
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "feature", "feat", Some(22))),
            route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &[6, 7, 8])),
            route("GET", "/repos/acme/widgets/pulls/6", 200, stack_pr(6, "b6", "main", Some(22))),
            route("GET", "/repos/acme/widgets/pulls/6/reviews?per_page=100&page=1", 200, "[]"),
            route("PUT", "/repos/acme/widgets/pulls/7/merge-async", 200, r#"{"status":"enqueued"}"#),
        ]
    });
    // In GitHub's merge queue is taken, not merged: nobody says it landed, or that it failed.
    let merge = rules::merge_stack(&client(&server), &named(&[6, 7]), "main", &MergeRequest::default());
    assert!(merge.landed().is_empty());
    assert_eq!(
        not_known(merge),
        "Asked just now, and GitHub put it in the merge queue. #6 and #7 may still merge."
    );
    server.find("PUT", "/repos/acme/widgets/pulls/7/merge-async");
}

#[test]
fn a_single_merge_of_a_linked_pull_request_takes_nothing_under_it() {
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "feature", "feat", Some(22))),
            route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &[6, 7])),
        ]
    });
    let err = refused(rules::merge_into(&client(&server), 7, "feat", &MergeRequest::default()));
    assert!(err.contains("would merge #6 and #7 into main"), "{err}");
    assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"));
}

/// Linked before or not, with the base's own pull request open or not: only the named ones are read
/// and sent.
#[test]
fn github_links_only_the_named_pull_requests_and_never_looks_under_the_base() {
    for linked in [false, true] {
        let server = serve(|_| {
            let group = linked.then_some(22);
            vec![
                route("GET", "/repos/acme/widgets/pulls/6", 200, stack_pr(6, "a", "test", group)),
                route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "b", "a", group)),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("test", &[6, 7])),
                route("POST", "/repos/acme/widgets/stacks", 201, "{}"),
            ]
        });
        let g = client(&server);
        g.link_stack(&[6, 7], "test").unwrap();
        assert!(g.link_stack(&[6, 7], "main").is_err());
        let seen = server.seen.lock().unwrap();
        assert!(seen.iter().all(|r| !r.path.contains('?') && !r.path.ends_with("/5")));
        let posts: Vec<_> = seen.iter().filter(|r| r.method == "POST").collect();
        assert_eq!(posts.len(), usize::from(!linked));
        if !linked {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&posts[0].body).unwrap(),
                serde_json::json!({"pull_requests":[6,7]})
            );
        }
    }
}

#[test]
fn github_adds_only_the_new_pull_requests_on_top_of_a_stack_that_ends_under_them() {
    for held in [vec![6, 7], vec![6, 7, 9]] {
        let grows = held.len() == 2;
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets/pulls/6", 200, stack_pr(6, "a", "test", Some(22))),
                route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "b", "a", Some(22))),
                route("GET", "/repos/acme/widgets/pulls/8", 200, stack_pr(8, "c", "b", None)),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("test", &held)),
                route("POST", "/repos/acme/widgets/stacks/22/add", 200, "{}"),
            ]
        });
        let linked = client(&server).link_stack(&[6, 7, 8], "test");
        assert_eq!(linked.is_ok(), grows, "{linked:?}");
        let seen = server.seen.lock().unwrap();
        let posts: Vec<_> = seen.iter().filter(|r| r.method == "POST").collect();
        assert_eq!(posts.len(), usize::from(grows));
        if grows {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&posts[0].body).unwrap(),
                serde_json::json!({"pull_requests":[8]})
            );
        }
    }
}

/// A stack through the base names the base's pull request, and one that sits elsewhere is named.
#[test]
fn github_refuses_an_existing_group_through_the_base_or_a_member_in_another_stack() {
    for (below, above, names) in [(Some(22), 22, "#5"), (Some(22), 23, "#7"), (None, 23, "#7")] {
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets/pulls/6", 200, stack_pr(6, "a", "test", below)),
                route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "b", "a", Some(above))),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &[5, 6, 7])),
            ]
        });
        let why = client(&server).link_stack(&[6, 7], "test").unwrap_err().to_string();
        assert!(why.contains(names) && why.contains("gh stack unstack"), "{why}");
        assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"));
    }
}

/// GitHub runs the merge in the background. A second request while one runs is answered 409.
#[test]
fn github_follows_a_merge_it_took_and_one_already_running_is_not_known_yet() {
    for (status, poll) in [(202, 200), (409, 200), (202, 404)] {
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets/pulls/7", 200, PR),
                route(
                    "PUT",
                    "/repos/acme/widgets/pulls/7/merge-async",
                    status,
                    r#"{"status":"pending","details":{"uuid":"u-1"}}"#,
                ),
                route(
                    "GET",
                    "/repos/acme/widgets/pulls/7/merge-async/u-1",
                    poll,
                    r#"{"status":"merged","details":{"sha":"ffff"}}"#,
                ),
            ]
        });
        let answer = client(&server)
            .merge_stack(7, &MergeRequest { close_source_branch: false, ..Default::default() })
            .unwrap();
        match (status, poll) {
            (202, 200) => assert_eq!(answer, MergeAnswer::Done),
            (409, _) => assert_eq!(answer, MergeAnswer::Later("GitHub is still merging #7.".into())),
            _ => assert!(
                matches!(&answer, MergeAnswer::Later(says) if says.contains("did not say how it went")),
                "{answer:?}"
            ),
        }
    }
}

/// GitHub says "merged" for the request. What landed is what each pull request shows afterwards: a
/// member is on the stack's base, though its own base is still the branch under it.
#[test]
fn a_group_merge_lands_only_what_github_shows_merged_as_planned() {
    let open = in_stack(&stack_pr(6, "b6", "test", None), "test", 1, 3);
    let mut held = members("test", &[6, 7, 8]);
    (held[0]["head"]["sha"], held[1]["head"]["sha"]) = ("aaaaaaaaaaaa".into(), "abcdabcdabcd".into());
    for (six, lands, says) in [
        (merged_pr(6, "test", "test", 1, "aaaaaaaaaaaa"), 2, ""),
        (open, 0, "GitHub does not show it merged yet"),
        (merged_pr(6, "release", "release", 1, "aaaaaaaaaaaa"), 0, "#6 merged into release, not test."),
        (
            merged_pr(6, "test", "test", 1, "eeeeeeeeeeee"),
            0,
            "#6 merged at eeeeeeeeeeee, not at aaaaaaaaaaaa as planned.",
        ),
    ] {
        let server = serve(|_| {
            let seven = in_stack(&stack_pr(7, "b7", "b6", None), "test", 2, 3);
            let then = merged_pr(7, "b6", "test", 2, "abcdabcdabcd");
            vec![
                route_then(
                    "GET",
                    "/repos/acme/widgets/pulls/7",
                    &[(200, seven.as_str()), (200, seven.as_str()), (200, then.as_str())],
                ),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_listing("test", held.clone())),
                route(
                    "PUT",
                    "/repos/acme/widgets/pulls/7/merge-async",
                    200,
                    r#"{"status":"merged","details":{"sha":"ffff"}}"#,
                ),
                route("GET", "/repos/acme/widgets/pulls/6", 200, six.as_str()),
                route("GET", "/repos/acme/widgets/pulls/6/reviews?per_page=100&page=1", 200, "[]"),
                route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
            ]
        });
        let request = MergeRequest {
            close_source_branch: false,
            head: Some("abcdabcdabcd".into()),
            ..Default::default()
        };
        let plan = [(6, Some("aaaaaaaaaaaa")), (7, Some("abcdabcdabcd"))];
        let merge = rules::merge_stack(&client(&server), &plan, "test", &request);
        let got: Vec<_> = merge.landed().to_vec();
        assert_eq!(got.len(), lands, "{merge:?}");
        assert!(got.iter().all(|p| p.state == PrState::Merged && p.lands_on() == "test"));
        if let [_, seven] = &got[..] {
            assert_eq!(seven.destination_branch, "b6", "its own base is kept");
        }
        match merge {
            rules::Merge::Landed(_) => assert_eq!(says, ""),
            rules::Merge::Unknown { asked, .. } => {
                assert_eq!(&*asked.yet, says);
                assert_eq!(asked.base, "test");
                let left: Vec<u64> = asked.prs.iter().map(|(id, _)| *id).collect();
                assert_eq!(left, [6, 7], "what is read again");
            }
            rules::Merge::Refused { why, .. } => assert_eq!(why.to_string(), says),
        }
        let seen = server.seen.lock().unwrap();
        let writes: Vec<_> = seen.iter().filter(|r| r.method != "GET").collect();
        assert_eq!(writes.len(), 1);
        let sent: serde_json::Value = serde_json::from_str(&writes[0].body).unwrap();
        assert_eq!(sent, serde_json::json!({"merge_method": "squash", "sha": "abcdabcdabcd"}));
    }
}

/// A second press, or a look after "not known yet", on a stack GitHub merged: both are on the
/// stack's base, and nothing is sent.
#[test]
fn a_stack_github_merged_reads_as_landed_on_its_base() {
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/6", 200, merged_pr(6, "test", "test", 1, "aaaaaaaaaaaa")),
            route("GET", "/repos/acme/widgets/pulls/7", 200, merged_pr(7, "b6", "test", 2, "abcdabcdabcd")),
            route("GET", "/repos/acme/widgets/stacks/22", 200, merged_stack("test", &[6, 7])),
            route("GET", "/repos/acme/widgets/pulls/6/reviews?per_page=100&page=1", 200, "[]"),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
        ]
    });
    let g = client(&server);
    let again = refused(rules::merge_stack(&g, &named(&[6, 7]), "test", &MergeRequest::default()));
    assert_eq!(again, "#7 is already merged into test.");
    let asked = rules::Asked {
        prs: vec![(6, Some("aaaaaaaaaaaa".into())), (7, Some("abcdabcdabcd".into()))],
        base: "test".into(),
        at: 0,
        yet: "GitHub has not answered".into(),
    };
    let looked = rules::look_again(&g, &asked);
    assert!(matches!(&looked, rules::Merge::Landed(all) if all.len() == 2), "{looked:?}");
    assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"));
}

/// GitHub's words for a refusal are in `message`, or under `details` for a stack merge it refused.
#[test]
fn a_refusal_carries_githubs_own_words_wherever_it_puts_them() {
    let alone = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, PR.replace("\"abcd\"", "\"abcdabcdabcd\"")),
            route(
                "PUT",
                "/repos/acme/widgets/pulls/7/merge",
                405,
                r#"{"message":"Pull Request is not mergeable"}"#,
            ),
        ]
    });
    let request = MergeRequest { head: Some("abcdabcdabcd".into()), ..Default::default() };
    let why = refused(rules::merge_into(&client(&alone), 7, "main", &request));
    assert!(why.ends_with("Pull Request is not mergeable"), "{why}");

    let stacked = serve(|_| {
        vec![
            route(
                "GET",
                "/repos/acme/widgets/pulls/7",
                200,
                in_stack(&stack_pr(7, "b7", "main", None), "main", 1, 1),
            ),
            route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &[7])),
            route(
                "PUT",
                "/repos/acme/widgets/pulls/7/merge-async",
                400,
                r#"{"status":"failed","details":{"message":"Pull request is in draft state"}}"#,
            ),
        ]
    });
    let why = refused(rules::merge_stack(&client(&stacked), &named(&[7]), "main", &MergeRequest::default()));
    assert!(why.ends_with("Pull request is in draft state") && !why.contains('{'), "{why}");
}

/// A read that fails before the request is a refusal: nothing was asked. An answer that breaks off
/// after it is not: GitHub has the request.
#[test]
fn only_a_merge_that_was_sent_can_be_not_known_yet() {
    let stacked = in_stack(&stack_pr(7, "b7", "main", None), "main", 1, 1);
    let unsent = serve(|_| {
        vec![
            route_then(
                "GET",
                "/repos/acme/widgets/pulls/7",
                &[(200, stacked.as_str()), (502, "bad gateway")],
            ),
            route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &[7])),
        ]
    });
    let merge = rules::merge_stack(&client(&unsent), &named(&[7]), "main", &MergeRequest::default());
    assert!(matches!(merge, rules::Merge::Refused { .. }), "{merge:?}");
    assert!(unsent.seen.lock().unwrap().iter().all(|r| r.method == "GET"));

    let broken = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets/pulls/7", 200, stacked.as_str()),
            route("GET", "/repos/acme/widgets/stacks/22", 200, stack_of("main", &[7])),
            route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
            route("PUT", "/repos/acme/widgets/pulls/7/merge-async", 202, r#"{"status":"pending"}"#).cut_off(),
        ]
    });
    let says =
        not_known(rules::merge_stack(&client(&broken), &named(&[7]), "main", &MergeRequest::default()));
    assert_eq!(says, "Asked just now, and GitHub has not answered. #7 may still merge.");
}

/// GitHub does not say in which order it lists a stack. The bases its members carry do.
#[test]
fn a_stack_is_read_bottom_first_however_github_lists_it() {
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let all = members("main", &[6, 7, 8]);
        let listed = order.iter().map(|at| all[*at].clone()).collect();
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets/pulls/8", 200, stack_pr(8, "b8", "b7", Some(22))),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_listing("main", listed)),
            ]
        });
        let group = client(&server).group_of(8).unwrap().unwrap();
        assert_eq!((group.base.as_str(), &group.open[..]), ("main", &[6, 7, 8][..]), "{order:?}");
    }
}

/// Two on one branch, or one that sits on nothing in the stack: no order is guessed and nothing is sent.
#[test]
fn a_stack_that_is_no_line_is_refused() {
    let onto = |n: u64, under: &str| serde_json::json!({"number": n, "state": "open", "head": {"ref": format!("b{n}")}, "base": {"ref": under}});
    let bare = |n: u64| serde_json::json!({"number": n, "state": "open", "head": {"ref": format!("b{n}")}});
    for listed in [
        vec![onto(6, "main"), onto(7, "b6"), onto(8, "b6")],
        vec![onto(6, "main"), onto(7, "main")],
        vec![onto(6, "b7"), onto(7, "b6")],
        vec![bare(6), bare(7)],
    ] {
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets/pulls/6", 200, stack_pr(6, "b6", "main", Some(22))),
                route("GET", "/repos/acme/widgets/pulls/7", 200, stack_pr(7, "b7", "b6", Some(22))),
                route("GET", "/repos/acme/widgets/stacks/22", 200, stack_listing("main", listed)),
            ]
        });
        let g = client(&server);
        let why = refused(rules::merge_stack(&g, &named(&[6, 7]), "main", &MergeRequest::default()));
        assert!(why.contains("does not read as one line of pull requests onto main"), "{why}");
        assert!(g.link_stack(&[6, 7], "main").is_err());
        assert!(server.seen.lock().unwrap().iter().all(|r| r.method == "GET"));
    }
}

/// Opened and reviewed are a search each; one that is refused leaves the other.
#[test]
fn where_a_person_worked_lately_is_two_searches() {
    const OPENED: &str = "/search/issues?q=is%3Apr%20author%3A%40me&sort=updated&per_page=100";
    const REVIEWED: &str =
        "/search/issues?q=is%3Apr%20reviewed-by%3A%40me%20-author%3A%40me&sort=updated&per_page=100";
    let one = |repo: &str, state: &str, merged: &str| {
        format!(
            r#"{{"items":[{{"state":"{state}","updated_at":"2026-12-22T00:00:00Z","repository_url":"https://api.github.com/repos/acme/{repo}","pull_request":{{"merged_at":{merged}}}}}]}}"#
        )
    };
    let opened = one("api", "closed", r#""2026-12-21T00:00:00Z""#);
    for (status, reviewed) in [(200, 1), (403, 0)] {
        let server = serve(|_| {
            vec![
                route("GET", OPENED, 200, opened.clone()),
                route("GET", REVIEWED, status, one("web", "open", "null")),
            ]
        });
        let got = client(&server).touched().unwrap();
        assert_eq!((got[0].repo.full_name().as_str(), got[0].state), ("acme/api", PrState::Merged));
        assert_eq!(got[0].at, "2026-12-21T00:00:00Z", "the day it was merged, not the last word on it");
        assert_eq!(got.iter().filter(|t| !t.mine).count(), reviewed);
    }
}

const UPLOAD: &str = "/user-attachments/assets?name=Shot%201.png&content_type=image%2Fpng&repository_id=42";

fn shot(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let file = dir.join(name);
    std::fs::write(&file, b"png bytes").unwrap();
    file
}

/// As GitHub's own command line does it: the bytes alone, the rest in the address.
#[test]
fn a_picture_goes_up_as_an_attachment_of_the_person() {
    let dir = tempfile::tempdir().unwrap();
    let at = "https://github.com/user-attachments/assets/0a1b";
    let server = serve(|_| {
        vec![
            route("GET", "/repos/acme/widgets", 200, r#"{"id":42}"#),
            route("POST", UPLOAD, 201, format!(r#"{{"url":"{at}"}}"#)),
        ]
    });
    let github = client(&server);
    assert_eq!(github.upload_picture(&shot(dir.path(), "Shot 1.png")).unwrap(), at);
    let sent = server.find("POST", UPLOAD);
    assert_eq!((sent.body.as_str(), sent.auth.as_deref()), ("png bytes", Some("Bearer secret")));
    assert!(github.files_go().takes());
}

/// A token or an account it does not take is told in words, and is no sign that the token is bad: that
/// would put the whole connection away.
#[test]
fn a_refused_upload_says_what_it_needs_and_leaves_the_connection_alone() {
    use murdock_core::artifact_files::{Kind, Refused};
    use murdock_core::forge::access;
    let dir = tempfile::tempdir().unwrap();
    let file = shot(dir.path(), "Shot 1.png");
    for (status, body, says) in [
        (404, "{}", "write access to acme/widgets"),
        (401, r#"{"message":"Bad credentials"}"#, "with this token: Bad credentials"),
        (403, r#"{"message":"Resource not accessible by personal access token"}"#, "with this token"),
        (422, r#"{"message":"file is broken"}"#, "file is broken"),
        (429, "{}", "again later"),
        (403, r#"{"message":"You have exceeded a secondary rate limit"}"#, "again later"),
    ] {
        let server = serve(|_| {
            vec![
                route("GET", "/repos/acme/widgets", 200, r#"{"id":42}"#),
                route("POST", UPLOAD, status, body),
            ]
        });
        let e = client(&server).upload_picture(&file).unwrap_err();
        assert!(format!("{e:#}").contains(says), "{status}: {e:#}");
        assert!(!matches!(ErrorKind::of(&e), ErrorKind::Auth | ErrorKind::Scope), "{status}: {e:#}");
        assert_eq!(Refused::about_the_file(&e), says != "again later", "{status}: {e:#}");
        let kept = access::read_refusal(&e, access::Action::Pictures).is_some();
        assert_eq!(kept, says.contains("write access") || says.contains("this token"), "{status}: {e:#}");
    }
    let server = serve(|_| vec![]);
    for (name, bytes) in [("notes.pdf", &b"pdf"[..]), ("empty.png", b"")] {
        let file = dir.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(Refused::kind_of(&client(&server).upload_picture(&file).unwrap_err()), Kind::Unsupported);
    }
    let big = std::fs::File::create(dir.path().join("big.png")).unwrap();
    big.set_len((10 << 20) + 1).unwrap();
    let e = client(&server).upload_picture(&dir.path().join("big.png")).unwrap_err();
    assert_eq!(Refused::kind_of(&e), Kind::TooBig);
    let own = GitHub::with_base_url(&server.base, "https://git.acme.test", repo(), "secret");
    assert!(!own.files_go().takes() && own.upload_picture(&file).is_err());
    assert!(server.seen.lock().unwrap().is_empty(), "none of them was sent");
}

/// The pictures of a Markdown artifact go up first and the text names where they are.
#[test]
fn a_markdown_artifact_takes_its_pictures_along() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.png"), b"\x89PNG").unwrap();
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "See ![the list](a.png)").unwrap();
    let up = "/user-attachments/assets?name=a.png&content_type=image%2Fpng&repository_id=42";
    let at = "https://github.com/user-attachments/assets/0a1b";
    let put = "/repos/acme/widgets/pulls/7/artifacts/notes";
    let publish = |status| {
        let server = serve(|_| {
            vec![
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("GET", "/repos/acme/widgets", 200, r#"{"id":42}"#),
                route("POST", up, status, format!(r#"{{"url":"{at}"}}"#)),
                route(
                    "GET",
                    "/repos/acme/widgets/pulls/7/artifacts?commit_oid=all&per_page=100&page=1",
                    200,
                    "[]",
                ),
                route("PUT", put, 200, r#"{"name":"notes","type":"generic"}"#),
            ]
        });
        let done = murdock_core::forge::artifacts::publish(&client(&server), 7, &notes, "notes", None);
        (server, done)
    };
    let (server, done) = publish(201);
    done.unwrap();
    assert_eq!(server.json("PUT", put)["body"], format!("See ![the list]({at})"));
    let (server, done) = publish(404);
    let e = format!("{:#}", done.unwrap_err());
    assert!(e.contains("a.png did not go up") && e.contains("write access"), "{e}");
    assert!(server.find_all("PUT", put).is_empty(), "no artifact with a hole in it");
}

/// Only what was closed unmerged from the branch of this repository, by one question.
#[test]
fn the_declined_ones_of_a_branch_are_asked_for_by_the_branch() {
    let row = |id: u64, merged: &str, from: &str| {
        PR.replace("contributor/widgets", from)
            .replace("\"number\":7", &format!("\"number\":{id}"))
            .replace("\"state\":\"open\"", &format!("\"state\":\"closed\",\"merged_at\":{merged}"))
    };
    let rows = [
        row(1, "null", "acme/widgets"),
        row(2, "\"2026-01-03T00:00:00Z\"", "acme/widgets"),
        row(3, "null", "acme/widgets-too"),
    ];
    let of = "/repos/acme/widgets/pulls?state=closed&head=acme%3Afeature&sort=updated&direction=desc&per_page=100&page=1";
    let server = serve(move |_| {
        vec![
            route("GET", "/user", 200, r#"{"login":"alice"}"#),
            route("GET", of, 200, format!("[{}]", rows.join(","))),
        ]
    });
    let ids = client(&server).declined_from("feature").unwrap().iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids, [1]);
}

/// The pull request itself does not say who closed it, and is read though its issue is not.
#[test]
fn who_declined_one_is_read_from_its_issue() {
    for (code, by) in [(200, Some("bo")), (500, None)] {
        let server = serve(move |_| {
            vec![
                route("GET", "/user", 200, r#"{"login":"alice"}"#),
                route("GET", "/repos/acme/widgets/pulls/7", 200, PR.replace("\"open\"", "\"closed\"")),
                route("GET", "/repos/acme/widgets/pulls/7/reviews?per_page=100&page=1", 200, "[]"),
                route("GET", "/repos/acme/widgets/issues/7", code, r#"{"closed_by":{"login":"bo"}}"#),
            ]
        });
        let pr = client(&server).get_pr(7).unwrap();
        assert_eq!((pr.state, pr.declined.unwrap().by.as_deref()), (PrState::Declined, by));
    }
}

#[test]
fn the_commits_of_a_pull_request_are_read_and_no_answer_is_an_error() {
    let of = "/repos/acme/widgets/pulls/7/commits?per_page=100&page=1";
    let server = serve(move |_| vec![route("GET", of, 200, r#"[{"sha":"aaaa"},{"sha":"bbbb"}]"#)]);
    assert_eq!(client(&server).commits_of(7).unwrap(), ["aaaa", "bbbb"]);
    assert!(client(&server).commits_of(8).is_err());
}
