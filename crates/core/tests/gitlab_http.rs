//! The GitLab adapter against recorded answers: the requests it makes and how it reads what
//! comes back. The answers are trimmed copies of what gitlab.com returned for the sandbox.

use murdock_bitbucket::testing::{route, serve};
use murdock_core::config::RepoRef;
use murdock_core::forge::gitlab::GitLab;
use murdock_core::forge::{
    BuildState, CommentOn, CreatePr, ErrorKind, Forge, InlineAnchor, Landed, MergeRequest, MergeStrategy,
    NewComment, NewReview, Posting, PrState, ProviderKind, build_summary,
};
use murdock_core::stack::merge::schedule;

const P: &str = "/projects/grp%2Fwidgets";

fn client(server: &murdock_bitbucket::testing::Server) -> GitLab {
    client_as(server, "glpat-secret")
}

/// With a token of its own, where what GitLab refuses it is remembered.
fn client_as(server: &murdock_bitbucket::testing::Server, token: &str) -> GitLab {
    let repo =
        RepoRef { provider: Some(ProviderKind::GitLab), workspace: "grp".into(), repo: "widgets".into() };
    GitLab::with_base_url(&server.base, "https://gitlab.com", repo, token)
}

const USER: &str = r#"{"id":1,"username":"alice","name":"Alice","avatar_url":"https://x/a.png"}"#;

const MR: &str = r#"{"iid":7,"title":"Draft: Fix widget","description":"Why","state":"opened","draft":true,
"author":{"username":"alice"},"source_branch":"feature","target_branch":"main","sha":"abcd0123abcd0123",
"source_project_id":5,"target_project_id":5,"user_notes_count":2,"created_at":"2026-01-01T00:00:00Z",
"updated_at":"2026-01-02T00:00:00Z","web_url":"https://gitlab.com/grp/widgets/-/merge_requests/7",
"reviewers":[{"id":2,"username":"bob"},{"id":3,"username":"cat"}],
"diff_refs":{"base_sha":"b0","start_sha":"s0","head_sha":"abcd0123abcd0123"}}"#;

fn reads(extra: Vec<murdock_bitbucket::testing::Route>) -> murdock_bitbucket::testing::Server {
    serve(move |_| {
        let mut r = vec![
            route("GET", "/user", 200, USER),
            route("GET", format!("{P}/merge_requests/7"), 200, MR),
            route(
                "GET",
                format!("{P}/merge_requests/7/approvals"),
                200,
                r#"{"approved_by":[{"user":{"username":"bob"}}]}"#,
            ),
            route(
                "GET",
                format!("{P}/merge_requests/7/reviewers"),
                200,
                r#"[{"user":{"username":"bob"},"state":"approved"},{"user":{"username":"cat"},"state":"requested_changes"}]"#,
            ),
        ];
        r.extend(extra);
        r.push(route("GET", format!("{P}/merge_requests/7/draft_notes?per_page=100&page=1"), 200, "[]"));
        r
    })
}

#[test]
fn a_merge_request_reads_with_its_verdicts_and_a_bearer_token() {
    let server = reads(vec![route(
        "GET",
        format!("{P}/merge_requests?state=opened&order_by=updated_at&per_page=100&page=1"),
        200,
        format!("[{MR}]"),
    )]);
    let gl = client(&server);
    assert_eq!(gl.list_open_prs().unwrap()[0].source_branch, "feature");
    let pr = gl.get_pr(7).unwrap();
    assert_eq!((pr.id, pr.state, pr.draft), (7, PrState::Open, true));
    assert_eq!(pr.title, "Fix widget");
    assert!(pr.author_is_me);
    assert_eq!(pr.approvals, 1);
    let cat = pr.reviewers.iter().find(|r| r.name == "cat").unwrap();
    assert!(cat.changes_requested && !cat.approved);
    assert_eq!(cat.id.as_deref(), Some("3"));
    assert_eq!(pr.source_url.as_deref(), Some("https://gitlab.com/grp/widgets.git"));
    assert_eq!(
        server.find("GET", &format!("{P}/merge_requests/7")).auth.as_deref(),
        Some("Bearer glpat-secret")
    );
}

#[test]
fn a_branch_finds_its_open_merge_request_before_a_closed_one() {
    let mr = MR.replace("feature", "feat/x");
    let closed = mr.replace(r#""state":"opened""#, r#""state":"closed""#).replace(r#""iid":7"#, r#""iid":6"#);
    let server = reads(vec![route(
        "GET",
        format!(
            "{P}/merge_requests?state=all&source_branch=feat%2Fx&order_by=updated_at&sort=desc&per_page=20"
        ),
        200,
        format!("[{closed},{mr}]"),
    )]);
    assert_eq!(client(&server).pr_for_branch("feat/x").unwrap().unwrap().id, 7);
}

const OF_FEATURE: &str =
    "merge_requests?state=all&source_branch=feature&order_by=updated_at&sort=desc&per_page";

fn feature_mr(id: u64, state: &str, project: u64) -> String {
    MR.replace(r#""iid":7"#, &format!(r#""iid":{id}"#))
        .replace(r#""state":"opened""#, &format!(r#""state":"{state}""#))
        .replace(r#""source_project_id":5"#, &format!(r#""source_project_id":{project}"#))
}

/// A stranger's fork has a branch of the same name: theirs is never the merge request of the branch here.
#[test]
fn a_branchs_merge_request_is_found_behind_the_newer_ones_of_forks() {
    let (own_fork, mine) = (feature_mr(7, "opened", 9), feature_mr(7, "merged", 5));
    let fork = own_fork.replace(r#""iid":7"#, r#""iid":6"#).replace("alice", "bob");
    let found = |server| client(&server).pr_for_branch("feature").unwrap().map(|p| (p.id, p.from_fork));
    let first = |rows: &str| route("GET", format!("{P}/{OF_FEATURE}=20"), 200, format!("[{rows}]"));
    assert_eq!(found(reads(vec![first(&format!("{fork},{mine}"))])), Some((7, false)));
    assert_eq!(found(reads(vec![first(&fork)])), None, "a stranger's");
    assert_eq!(found(reads(vec![first(&own_fork)])), Some((7, true)), "a fork of mine");

    let full = vec![fork.as_str(); 20].join(",");
    let open = format!("{P}/{}=100&page=1", OF_FEATURE.replace("all", "opened"));
    let all = format!("{P}/{OF_FEATURE}=100&page=1");
    let none_open = route("GET", &open, 200, format!("[{full}]"));
    let rest = route("GET", &all, 200, format!("[{full},{mine}]"));
    assert_eq!(found(reads(vec![first(&full), none_open, rest])), Some((7, false)));
    let ended = vec![mine.as_str(); 20].join(",");
    let old = route("GET", &open, 200, format!("[{}]", feature_mr(3, "opened", 5)));
    let approvals = route("GET", format!("{P}/merge_requests/3/approvals"), 200, "{}");
    let reviewers = route("GET", format!("{P}/merge_requests/3/reviewers"), 200, "[]");
    assert_eq!(found(reads(vec![first(&ended), old, approvals, reviewers])), Some((3, false)));
}

/// GitLab answers 200 to a new target for a merge request that merged, and leaves it as it was.
#[test]
fn what_gitlab_took_and_did_not_do_is_refused() {
    let server = |after: String| {
        serve(move |_| {
            vec![
                route("GET", "/user", 200, USER),
                route("PUT", format!("{P}/merge_requests/7"), 200, after.clone()),
                route("GET", format!("{P}/merge_requests/7"), 200, after),
                route("GET", format!("{P}/merge_requests/7/approvals"), 200, "{}"),
                route("GET", format!("{P}/merge_requests/7/reviewers"), 200, "[]"),
            ]
        })
    };
    let (ended, open) = (server(feature_mr(7, "merged", 5)), server(MR.into()));
    let merged = client(&ended);
    assert_eq!(merged.update_pr_destination(7, "main").unwrap().destination_branch, "main");
    let e = merged.update_pr_destination(7, "other").unwrap_err();
    assert!(e.is::<murdock_http::ActionRefused>(), "{e:#}");
    assert_eq!(
        merged.decline(7, None).unwrap().state,
        PrState::Merged,
        "it ended, as a folded one may meanwhile"
    );
    assert!(client(&open).decline(7, None).is_err(), "it is still open");
    let by = r#"{"closed_by":{"username":"bo"},"#;
    let closed = server(feature_mr(7, "closed", 5).replacen('{', by, 1));
    let pr = client(&closed).decline(7, None).unwrap();
    assert_eq!((pr.state, pr.declined.unwrap().by.as_deref()), (PrState::Declined, Some("bo")));
    assert!(client(&closed).decline(7, Some("Not now")).is_err(), "that would be lost here");
}

#[test]
fn discussions_become_threads_without_the_hosts_own_notes() {
    let server = reads(vec![route(
        "GET",
        format!("{P}/merge_requests/7/discussions?per_page=100&page=1"),
        200,
        r#"[
          {"id":"d1","notes":[{"id":10,"body":"added 1 commit","system":true,"author":{"username":"alice"},"created_at":"2026-01-01"}]},
          {"id":"d2","notes":[
            {"id":11,"body":"Why this?","author":{"username":"bob"},"created_at":"2026-01-02","resolvable":true,"resolved":true,
             "position":{"new_path":"src/a.rs","old_path":"src/a.rs","new_line":4}},
            {"id":12,"body":"Because.","author":{"username":"alice"},"created_at":"2026-01-03","resolvable":true,"resolved":true}]},
          {"id":"d3","notes":[{"id":13,"body":"Looks good","author":{"username":"bob"},"created_at":"2026-01-04"}]}
        ]"#,
    )]);
    let comments = client(&server).comments(7).unwrap();
    assert_eq!(comments.iter().map(|c| c.id).collect::<Vec<_>>(), vec![11, 12, 13]);
    let reply = &comments[1];
    assert_eq!(reply.parent, Some(11));
    assert!(reply.resolved && reply.author_is_me);
    assert_eq!(reply.inline.as_ref().map(|a| (a.path.as_str(), a.to)), Some(("src/a.rs", Some(4))));
    assert!(comments[2].inline.is_none() && !comments[2].resolved);
}

#[test]
fn writes_use_gitlabs_merge_request_endpoints() {
    let server = reads(vec![
        route("POST", format!("{P}/merge_requests"), 201, MR),
        route("POST", format!("{P}/merge_requests/7/approve"), 201, "{}"),
        route("PUT", format!("{P}/merge_requests/7/merge"), 200, MR),
        route("PUT", format!("{P}/merge_requests/7"), 200, MR),
        route(
            "POST",
            format!("{P}/merge_requests/7/discussions"),
            201,
            r#"{"id":"d9","notes":[{"id":20,"body":"x","author":{"username":"alice"}}]}"#,
        ),
        route(
            "POST",
            format!("{P}/merge_requests/7/notes"),
            201,
            r#"{"id":21,"body":"y","author":{"username":"alice"}}"#,
        ),
        route("GET", format!("{P}/merge_requests/7/raw_diffs"), 404, "{}"),
    ]);
    let gl = client(&server);
    let new = CreatePr {
        source_branch: "feature".into(),
        destination_branch: "main".into(),
        title: "Fix widget".into(),
        description: "Why".into(),
        draft: true,
        stays: false,
    };
    let asked = gl.open_pr(&new, &["987"]).unwrap();
    assert_eq!(asked.unasked[0].id, "987", "its answer does not name them");
    let created = server.json("POST", &format!("{P}/merge_requests"));
    assert_eq!(created["title"], "Draft: Fix widget");
    assert_eq!(created["target_branch"], "main");
    assert_eq!(created["reviewer_ids"], serde_json::json!([987]));

    gl.approve(7, "abcd0123abcd0123").unwrap();
    assert_eq!(server.json("POST", &format!("{P}/merge_requests/7/approve"))["sha"], "abcd0123abcd0123");
    gl.merge(
        7,
        &MergeRequest {
            strategy: MergeStrategy::Squash,
            message: Some("m".into()),
            close_source_branch: true,
            head: Some("abcd0123abcd0123".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let merged = server.json("PUT", &format!("{P}/merge_requests/7/merge"));
    assert_eq!(
        (merged["squash"].as_bool(), merged["squash_commit_message"].as_str()),
        (Some(true), Some("m"))
    );
    assert_eq!(merged["should_remove_source_branch"], true);
    assert_eq!(merged["sha"], "abcd0123abcd0123");
    // Said, not left out: GitLab then goes by what the merge request was opened with.
    gl.merge(7, &MergeRequest { close_source_branch: false, kept: true, ..Default::default() }).unwrap();
    let sent = server.find_all("PUT", &format!("{P}/merge_requests/7/merge"));
    let kept: serde_json::Value = serde_json::from_str(&sent[1].body).unwrap();
    assert_eq!(kept["should_remove_source_branch"], false);

    gl.set_reviewers(7, &["2", "3"]).unwrap();
    assert_eq!(
        server.json("PUT", &format!("{P}/merge_requests/7"))["reviewer_ids"],
        serde_json::json!([2, 3])
    );

    let line = InlineAnchor::line("src/a.rs", Some(4), None);
    let c = gl
        .comment(
            Posting::for_a_test(),
            7,
            "x",
            &CommentOn::line(line, Some(&"abcd0123abcd0123".into())).unwrap(),
        )
        .unwrap();
    assert_eq!(c.inline.unwrap().to, Some(4));
    let pos = &server.json("POST", &format!("{P}/merge_requests/7/discussions"))["position"];
    assert_eq!((pos["head_sha"].as_str(), pos["new_line"].as_u64()), (Some("abcd0123abcd0123"), Some(4)));
    gl.comment(Posting::for_a_test(), 7, "y", &CommentOn::Change).unwrap();
}

#[test]
fn a_review_is_drafted_then_published_at_once() {
    let server = reads(vec![
        route("GET", format!("{P}/merge_requests/7/raw_diffs"), 404, "{}"),
        route("POST", format!("{P}/merge_requests/7/draft_notes"), 201, r#"{"id":30}"#),
        route("POST", format!("{P}/merge_requests/7/draft_notes/bulk_publish"), 204, ""),
    ]);
    let line = InlineAnchor::line("src/a.rs", Some(4), None);
    let head = Some("abcd0123abcd0123".into());
    let a = NewComment { inline: Some(line), head, ..NewComment::general("a") };
    let review = NewReview { comments: &[a], summary: Some("all"), verdict: None };
    let mut heard = Vec::new();
    let mut landed = |what: Landed| {
        heard.push(format!("{what:?}").chars().take(7).collect::<String>());
        Ok(())
    };
    client(&server).submit_review(7, &review, &mut landed).unwrap();
    assert_eq!(heard, ["Comment", "Summary"]);
    assert_eq!(server.json("POST", &format!("{P}/merge_requests/7/draft_notes"))["position"]["new_line"], 4);
    server.find("POST", &format!("{P}/merge_requests/7/draft_notes/bulk_publish"));
}

/// What gitlab.com holds a range to: the numbers of each end on both sides, `type` where it is on
/// one, and the code its page finds the line by. Asked of it, it answers the same position.
const RANGE: &str = r#"{"old_path":"old_name.py","new_path":"new_name.py","position_type":"text",
"base_sha":"b0","start_sha":"s0","head_sha":"abcd0123abcd0123","old_line":20,"line_range":{
"start":{"line_code":"791db0fbe8ce45222a34314f8713330eeb6d9331_18_20","old_line":18,"new_line":20},
"end":{"line_code":"791db0fbe8ce45222a34314f8713330eeb6d9331_20_22","type":"old","old_line":20,"new_line":null}}}"#;

#[test]
fn a_range_goes_up_and_comes_back_with_both_its_ends() {
    let note = format!(r#"{{"id":"d9","notes":[{{"id":20,"body":"x","position":{RANGE}}}]}}"#);
    let server = reads(vec![
        route(
            "GET",
            format!("{P}/merge_requests/7/raw_diffs"),
            200,
            include_str!("fixtures/gitlab_raw_diffs.txt"),
        ),
        route("POST", format!("{P}/merge_requests/7/discussions"), 201, note),
    ]);
    let mut at = InlineAnchor::line("new_name.py", None, Some(20));
    at.start_from = Some(18);
    let on = CommentOn::line(at.clone(), Some(&"abcd0123abcd0123 main".into())).unwrap();
    let c = client(&server).comment(Posting::for_a_test(), 7, "x", &on).unwrap();
    assert_eq!(c.inline, Some(at));
    let sent = &server.json("POST", &format!("{P}/merge_requests/7/discussions"))["position"];
    assert_eq!(*sent, serde_json::from_str::<serde_json::Value>(RANGE).unwrap());
}

#[test]
fn a_range_from_a_removed_line_to_an_added_one_has_a_side_at_each_end() {
    let thread = r#"[{"id":"d1","notes":[{"id":1,"body":"x","position":{"new_path":"a.py","old_path":"a.py",
        "old_line":null,"new_line":31,"line_range":{"start":{"type":"old","old_line":30,"new_line":null},
        "end":{"type":"new","old_line":null,"new_line":31}}}}]}]"#;
    let path = format!("{P}/merge_requests/7/discussions?per_page=100&page=1");
    let server = reads(vec![route("GET", path, 200, thread)]);
    let mut at = InlineAnchor::line("a.py", Some(31), None);
    at.start_from = Some(30);
    assert_eq!(client(&server).comments(7).unwrap()[0].inline, Some(at));
}

/// gitlab.com refuses such a comment alone with this answer. In a review it takes the draft, with no
/// `line_code`, then publishes the others and answers 204.
#[test]
fn a_line_gitlab_cannot_place_is_refused_by_name_and_leaves_no_draft() {
    let server = reads(vec![
        route("GET", format!("{P}/merge_requests/7/raw_diffs"), 200, ""),
        route(
            "POST",
            format!("{P}/merge_requests/7/discussions"),
            400,
            r#"{"message":"400 Bad request - Note {:line_code=>[\"can't be blank\", \"must be a valid line code\"]}"}"#,
        ),
        route(
            "POST",
            format!("{P}/merge_requests/7/draft_notes"),
            201,
            r#"{"id":30,"note":"x","line_code":null,"position":{"new_path":"big.txt","new_line":3}}"#,
        ),
        route("DELETE", format!("{P}/merge_requests/7/draft_notes/30"), 204, ""),
    ]);
    let gl = client(&server);
    let c = NewComment {
        body: "x".into(),
        inline: Some(InlineAnchor::line("big.txt", Some(3), None)),
        parent: None,
        head: Some("abcd0123abcd0123".into()),
    };
    let alone = gl.comment(Posting::for_a_test(), 7, &c.body, &c.on().unwrap()).map(drop).unwrap_err();
    let review = gl
        .submit_review(7, &NewReview { comments: &[c], summary: None, verdict: None }, &mut |_| {
            panic!("nothing landed")
        })
        .unwrap_err();
    for e in [alone, review] {
        assert!(e.to_string().contains("big.txt:3"), "{e:#}");
    }
    server.find("DELETE", &format!("{P}/merge_requests/7/draft_notes/30"));
}

/// What the pipelines `list` of merge request 7 say of its head, each job of pipeline N as `jobs` has it.
fn on_the_head(
    list: &str,
    extra: Vec<murdock_bitbucket::testing::Route>,
) -> (murdock_bitbucket::testing::Server, Option<(String, BuildState)>) {
    let job = |id: u64, status: &str| {
        let path = format!("{P}/pipelines/{id}/jobs?include_retried=false&per_page=100&page=1");
        route("GET", path, 200, format!(r#"[{{"id":{id},"name":"test","status":"{status}"}}]"#))
    };
    let mut routes = vec![
        route("GET", format!("{P}/merge_requests/7/pipelines?per_page=20"), 200, list),
        job(40, "success"),
        job(41, "failed"),
        job(42, "manual"),
        route("GET", format!("{P}/deployments?order_by=id&sort=desc&per_page=50"), 200, "[]"),
    ];
    routes.extend(extra);
    let server = reads(routes);
    let builds = client(&server).commit_builds(7, "abcd0123abcd0123").unwrap();
    (server, build_summary(&builds))
}

/// Right after a push the newest pipeline of a merge request is still the one of the commit before.
#[test]
fn the_pass_of_the_commit_before_is_no_build_of_the_new_one() {
    let old = r#"{"id":40,"sha":"0000aaaa","ref":"feature","status":"success"}"#;
    assert_eq!(on_the_head(&format!("[{old}]"), vec![]).1, None, "not begun");
    let failed = r#"{"id":41,"sha":"abcd0123abcd0123","ref":"feature","status":"failed"}"#;
    let (_, says) = on_the_head(&format!("[{old},{failed}]"), vec![]);
    assert_eq!(says, Some(("1 build failed".into(), BuildState::Failed)));
}

/// A merge request's own pipelines are listed before those of its branch, whatever is in them.
#[test]
fn a_pipeline_with_only_manual_jobs_hides_no_other_of_the_commit() {
    let list = r#"[{"id":42,"sha":"abcd0123abcd0123","ref":"refs/merge-requests/7/head","status":"manual"},
        {"id":40,"sha":"abcd0123abcd0123","ref":"feature","status":"success"}]"#;
    assert_eq!(on_the_head(list, vec![]).1, Some(("build passed".into(), BuildState::Passed)));
}

/// A merged results pipeline runs on a commit of its own, whose second parent is the merge request's head.
#[test]
fn a_merged_results_pipeline_counts_for_the_head_it_merged_alone() {
    let list = r#"[{"id":40,"sha":"eeee","ref":"refs/merge-requests/7/merge","status":"success"},
        {"id":41,"sha":"dddd","ref":"refs/merge-requests/7/merge","status":"failed"}]"#;
    let passed = Some(("build passed".to_string(), BuildState::Passed));
    let made = r#"{"id":"eeee","parent_ids":["1111","abcd0123abcd0123"]}"#;
    let of_before = r#"{"id":"eeee","parent_ids":["abcd0123abcd0123","0000aaaa"]}"#;
    let gone = r#"{"message":"404 Commit Not Found"}"#;
    for (status, commit, want) in [(200, made, passed), (200, of_before, None), (404, gone, None)] {
        let at = format!("{P}/repository/commits/eeee");
        let (server, says) = on_the_head(list, vec![route("GET", at, status, commit)]);
        assert_eq!(says, want, "{commit}");
        let asked = server.seen.lock().unwrap().iter().filter(|r| r.path.contains("/commits/")).count();
        assert_eq!(asked, 1, "only the newest is looked up");
    }
}

/// What a page shows of merge request 7 at `abcd0123abcd0123`, and what it asks beyond the builds the host lists.
/// Read twice: what a merged results pipeline ran on never changes, so it is asked once.
#[test]
fn a_page_asks_no_more_for_a_built_commit_and_lists_no_build_of_a_commit_before() {
    use murdock_core::forge::unbuilt::{Unbuilt, on_page};
    let one = |sha: &str, of: &str| format!(r#"[{{"id":40,"sha":"{sha}","ref":"{of}","status":"success"}}]"#);
    let merge = "refs/merge-requests/7/merge";
    let made = |of: &str| format!(r#"{{"id":"eeee","parent_ids":["1111","{of}"]}}"#);
    let head = "abcd0123abcd0123";
    let cases = [
        ("its own", one(head, "feature"), String::new(), None, 0, 0),
        ("its own, merged", one("eeee", merge), made(head), None, 1, 0),
        ("before", one("0000aaaa", "feature"), String::new(), Some(Unbuilt::Soon), 1, 1),
        ("before, merged", one("eeee", merge), made("0000aaaa"), Some(Unbuilt::Soon), 2, 1),
    ];
    for (what, list, commit, unbuilt, first, again) in cases {
        let commit = route("GET", format!("{P}/repository/commits/eeee"), 200, commit);
        let (server, _) = on_the_head(&list, vec![commit]);
        let host = client(&server);
        for more in [first, again] {
            let listed = host.builds(7);
            let before = server.seen.lock().unwrap().len();
            let pr = {
                let fake = murdock_core::forge::fake::FakeForge::new(ProviderKind::GitLab);
                murdock_core::forge::PullRequest {
                    id: 7,
                    ..fake.get_pr(fake.open_as("bo", "feat", "main")).unwrap()
                }
            };
            let (own, why) = on_page(None, &host, &pr, head, listed, || host.built_before(7, head)).unwrap();
            assert_eq!((own.is_empty(), why), (unbuilt.is_some(), unbuilt), "{what}");
            assert_eq!(server.seen.lock().unwrap().len() - before, more, "{what}");
        }
    }
}

/// The jobs of a pipeline gitlab.com called `manual` and would merge: one passed, one failed that
/// may, one waits for a person, one was skipped.
#[test]
fn a_job_nobody_started_or_that_may_fail_holds_nothing_back() {
    let server = reads(vec![
        route(
            "GET",
            format!("{P}/merge_requests/7/pipelines?per_page=20"),
            200,
            r#"[{"id":40,"sha":"abcd0123abcd0123","status":"manual"}]"#,
        ),
        route(
            "GET",
            format!("{P}/pipelines/40/jobs?include_retried=false&per_page=100&page=1"),
            200,
            r#"[{"id":1,"name":"test","status":"success","allow_failure":false},
                {"id":2,"name":"may fail","status":"failed","allow_failure":true,"failure_reason":"script_failure"},
                {"id":3,"name":"by hand","status":"manual","allow_failure":false},
                {"id":4,"name":"after","status":"skipped","allow_failure":false}]"#,
        ),
        route("GET", format!("{P}/deployments?order_by=id&sort=desc&per_page=50"), 200, "[]"),
    ]);
    let builds = client(&server).builds(7).unwrap();
    let mut names: Vec<&str> = builds.iter().map(|b| b.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["may fail", "test"]);
    assert_eq!(build_summary(&builds), Some(("builds passed".into(), BuildState::Passed)));
}

#[test]
fn a_review_that_cannot_all_go_drafts_none_of_it() {
    let server =
        reads(vec![route("GET", format!("{P}/merge_requests/7/discussions?per_page=100&page=1"), 200, "[]")]);
    let batch = [NewComment::general("a"), NewComment { parent: Some(404), ..NewComment::general("b") }];
    let mut landed = 0;
    let e = client(&server)
        .submit_review(7, &NewReview { comments: &batch, summary: None, verdict: None }, &mut |_| {
            landed += 1;
            Ok(())
        })
        .unwrap_err();
    assert!(e.to_string().contains("404"), "{e:#}");
    assert_eq!(landed, 0);
}

/// The answer to a draft got lost, so the try that made it could not take it back.
#[test]
fn a_draft_left_by_a_lost_answer_does_not_go_up_beside_the_new_one() {
    let left = r#"[{"id":28,"note":"a","discussion_id":null,"position":{"new_path":null,"new_line":null}},
        {"id":29,"note":"another, from the host's own page","discussion_id":null,"position":null}]"#;
    let server = reads(vec![
        route("GET", format!("{P}/merge_requests/7/draft_notes?per_page=100&page=1"), 200, left),
        route("DELETE", format!("{P}/merge_requests/7/draft_notes/28"), 204, ""),
        route("POST", format!("{P}/merge_requests/7/draft_notes"), 201, r#"{"id":30}"#),
        route("POST", format!("{P}/merge_requests/7/draft_notes/bulk_publish"), 204, ""),
    ]);
    let batch = [NewComment::general("a")];
    let review = NewReview { comments: &batch, summary: None, verdict: None };
    // A delete of 29 has no route here, and would fail.
    client(&server).submit_review(7, &review, &mut |_| Ok(())).unwrap();
    server.find("DELETE", &format!("{P}/merge_requests/7/draft_notes/28"));
}

#[test]
fn a_review_that_is_not_published_takes_its_drafts_back() {
    let server = reads(vec![
        route("POST", format!("{P}/merge_requests/7/draft_notes"), 201, r#"{"id":30}"#),
        route("POST", format!("{P}/merge_requests/7/draft_notes/bulk_publish"), 500, "{}"),
        route("DELETE", format!("{P}/merge_requests/7/draft_notes/30"), 204, ""),
    ]);
    let batch = [NewComment::general("a")];
    client(&server)
        .submit_review(7, &NewReview { comments: &batch, summary: None, verdict: None }, &mut |_| {
            panic!("nothing landed")
        })
        .unwrap_err();
    server.find("DELETE", &format!("{P}/merge_requests/7/draft_notes/30"));
}

#[test]
fn the_project_decides_which_merges_are_offered() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", P, 200, r#"{"merge_method":"ff","squash_option":"never"}"#),
        ]
    });
    let gl = client(&server);
    assert!(!gl.capabilities().strategies_read);
    gl.warm();
    let caps = gl.capabilities();
    assert!(caps.strategies_read);
    assert_eq!(caps.merge_strategies, vec![MergeStrategy::FastForward]);
    assert!(!caps.request_changes);
}

#[test]
fn a_squash_gets_a_merge_commit_unless_the_project_fast_forwards() {
    for (method, adds) in [("ff", false), ("merge", true), ("rebase_merge", true)] {
        let project = format!(r#"{{"merge_method":"{method}","squash_option":"default_on"}}"#);
        let server = serve(|_| vec![route("GET", "/user", 200, USER), route("GET", P, 200, project.clone())]);
        let gl = client(&server);
        assert!(!gl.capabilities().merge_after_squash, "nothing is claimed before the project is read");
        gl.warm();
        assert_eq!(gl.capabilities().merge_after_squash, adds, "{method}");
    }
}

#[test]
fn a_missing_permission_is_a_scope_and_names_what_to_add() {
    let server = reads(vec![route(
        "DELETE",
        format!("{P}/merge_requests/7/notes/5"),
        403,
        r#"{"error":"insufficient_granular_scope","error_description":"Access denied: This operation requires a fine-grained personal access token with the following project permissions: [Work Item: Delete]."}"#,
    )]);
    let e = client(&server).delete_comment(7, 5).unwrap_err();
    assert_eq!(ErrorKind::of(&e), ErrorKind::Scope);
    let (required, _, _) =
        murdock_core::forge::access::read_refusal(&e, murdock_core::forge::access::Action::Comment).unwrap();
    assert_eq!(required, vec!["Work Item: Delete".to_string()]);
}

#[test]
fn an_approval_gitlab_will_not_take_does_not_expire_the_token() {
    let server = reads(vec![route(
        "POST",
        format!("{P}/merge_requests/7/approve"),
        401,
        r#"{"message":"401 Unauthorized"}"#,
    )]);
    let e = client(&server).approve(7, "abc").unwrap_err();
    assert_eq!(ErrorKind::of(&e), ErrorKind::Other);
    assert!(e.to_string().contains("authors"), "{e}");
}

#[test]
fn a_refused_token_is_credentials() {
    let server = serve(|_| {
        vec![route("GET", format!("{P}/merge_requests/7"), 401, r#"{"message":"401 Unauthorized"}"#)]
    });
    let e = client(&server).get_pr(7).unwrap_err();
    assert_eq!(ErrorKind::of(&e), ErrorKind::Auth);
}

#[test]
fn a_job_that_deployed_links_its_environment() {
    let server = reads(vec![
        route(
            "GET",
            format!("{P}/merge_requests/7/pipelines?per_page=20"),
            200,
            r#"[{"id":40,"sha":"abcd0123abcd0123","status":"success"}]"#,
        ),
        route(
            "GET",
            format!("{P}/pipelines/40/jobs?include_retried=false&per_page=100&page=1"),
            200,
            r#"[{"id":1,"name":"test","status":"success","web_url":"https://gl/jobs/1"},{"id":2,"name":"review","status":"success","web_url":"https://gl/jobs/2"}]"#,
        ),
        route(
            "GET",
            format!("{P}/deployments?order_by=id&sort=desc&per_page=50"),
            200,
            r#"[{"sha":"abcd0123abcd0123","environment":{"name":"review/feature","external_url":"https://feature.review.dev"},"deployable":{"web_url":"https://gl/jobs/2"}},
                {"sha":"old","environment":{"name":"review/x","external_url":"https://x.dev"},"deployable":{"web_url":"https://gl/jobs/1"}}]"#,
        ),
    ]);
    let builds = client(&server).builds(7).unwrap();
    let review = builds.iter().find(|b| b.name.contains("review")).unwrap();
    assert_eq!(review.links[0].url, "https://feature.review.dev");
    assert_eq!(review.links[0].title, "review/feature");
    assert!(
        builds.iter().find(|b| b.name.contains("test")).unwrap().links.is_empty(),
        "another commit's deploy"
    );
}

#[test]
fn a_job_finds_its_pipeline_and_the_pipelines_test_report_names_its_failures() {
    let server = serve(|_| {
        vec![
            route("GET", format!("{P}/jobs/55"), 200, r#"{"id":55,"pipeline":{"id":900}}"#),
            route(
                "GET",
                format!("{P}/pipelines/900"),
                200,
                r#"{"id":900,"status":"failed","web_url":"https://gitlab.com/grp/widgets/-/pipelines/900"}"#,
            ),
            route(
                "GET",
                format!("{P}/pipelines/900/jobs?per_page=100&page=1"),
                200,
                r#"[{"id":55,"name":"test","status":"failed","duration":61.4}]"#,
            ),
            route(
                "GET",
                format!("{P}/pipelines/900/test_report"),
                200,
                r#"{"test_suites":[{"name":"test","test_cases":[
                  {"name":"reads","classname":"cache","status":"success"},
                  {"name":"expires","classname":"cache","status":"failed","system_output":"expected 1, got 2","file":"spec/cache_spec.rb"}]},
                  {"name":"lint","test_cases":[{"name":"style","status":"error","stack_trace":"boom"}]}]}"#,
            ),
        ]
    });
    let gl = client(&server);
    let build = murdock_core::forge::Build {
        name: "test".into(),
        state: murdock_core::forge::BuildState::Failed,
        url: Some("https://gitlab.com/grp/widgets/-/jobs/55".into()),
        description: None,
        updated_on: String::new(),
        links: Vec::new(),
        ran_on: None,
    };
    let id = gl.ci_run_of(&build).unwrap().expect("the job's pipeline");
    assert_eq!(id, "900");
    let run = gl.ci_run(&id).unwrap();
    assert_eq!(run.steps[0].seconds, Some(61));
    let all = gl.ci_tests(&id, None).unwrap();
    assert_eq!(all.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["cache › expires", "style"]);
    assert_eq!(all[0].message.as_deref(), Some("expected 1, got 2"));
    let one = gl.ci_tests(&id, Some("test")).unwrap();
    assert_eq!(one.len(), 1);
}

#[test]
fn what_a_merge_takes_falls_back_to_the_one_status_every_server_has() {
    let asked = |graphql: &str, status: &str| {
        let mr = MR.replacen('{', &format!(r#"{{"detailed_merge_status":"{status}","#), 1);
        let server = serve(|_| {
            vec![
                route("GET", "/user", 200, USER),
                route("GET", format!("{P}/merge_requests/7"), 200, &mr),
                route("GET", format!("{P}/merge_requests/7/approvals"), 200, "{}"),
                route("POST", "/graphql", 200, graphql),
            ]
        });
        let gl = client(&server);
        let rules = gl.merge_rules(&gl.get_pr(7).unwrap()).unwrap().unwrap();
        (rules.refusal(), rules.only_waits(), rules.may_edit)
    };
    let checks = r#"{"data":{"project":{"mergeRequest":{"detailedMergeStatus":"CI_STILL_RUNNING","userPermissions":{"canMerge":true,"updateMergeRequest":false},"approvalsRequired":2,"approvalsLeft":1,
        "mergeabilityChecks":[{"identifier":"NOT_OPEN","status":"SUCCESS"},{"identifier":"CI_MUST_PASS","status":"FAILED"},{"identifier":"NEED_REBASE","status":"INACTIVE"}]}}}}"#;
    assert_eq!(
        asked(checks, "mergeable"),
        (Some("A required build has not finished".into()), true, Some(false))
    );
    let older = r#"{"errors":[{"message":"Field 'mergeabilityChecks' doesn't exist"}]}"#;
    assert_eq!(
        asked(older, "discussions_not_resolved"),
        (Some("Open threads have to be resolved".into()), false, None)
    );
    assert_eq!(asked(older, "mergeable"), (None, false, None));
    // It fails the conflict check until it has tried the merge.
    let untried = r#"{"data":{"project":{"mergeRequest":{"detailedMergeStatus":"CHECKING","mergeabilityChecks":[{"identifier":"CONFLICT","status":"FAILED"}]}}}}"#;
    assert_eq!(asked(untried, "checking"), (Some("Still being checked: conflicts".into()), true, None));
}

#[test]
fn a_new_text_is_all_that_gitlab_is_sent_and_a_draft_stays_one() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", format!("{P}/merge_requests/7"), 200, MR),
            route("GET", format!("{P}/merge_requests/7/approvals"), 200, "{}"),
            route("PUT", format!("{P}/merge_requests/7"), 200, MR),
        ]
    });
    let sent = |title, text| {
        client(&server).update_pr_text(7, title, text).unwrap();
        let last = server.find_all("PUT", &format!("{P}/merge_requests/7")).pop().unwrap();
        serde_json::from_str::<serde_json::Value>(&last.body).unwrap()
    };
    assert_eq!(sent(Some("New"), None), serde_json::json!({"title": "Draft: New"}));
    assert_eq!(sent(None, Some("Why")), serde_json::json!({"description": "Why"}));
}

#[test]
fn auto_merge_names_the_reviewed_commit_and_checks_the_hosts_answer() {
    let path = format!("{P}/merge_requests/7");
    let server = reads(vec![
        route(
            "PUT",
            format!("{path}/merge"),
            200,
            r#"{"state":"opened","merge_when_pipeline_succeeds":true,"sha":"abcdabcdabcd"}"#,
        ),
        route("POST", format!("{path}/cancel_auto_merge"), 201, r#"{"merge_when_pipeline_succeeds":false}"#),
    ]);
    let gl = client(&server);
    let mut req =
        MergeRequest { message: Some("reviewed".into()), close_source_branch: false, ..Default::default() };
    assert!(gl.schedule_merge(7, &req).is_err());
    req.head = Some("abcdabcdabcd".into());
    assert!(!gl.schedule_merge(7, &req).unwrap());
    assert_eq!(
        server.json("PUT", &format!("{path}/merge")),
        serde_json::json!({
            "auto_merge":true, "merge_when_pipeline_succeeds":true, "sha":"abcdabcdabcd", "squash":true, "squash_commit_message":"reviewed",
            "should_remove_source_branch":false,
        })
    );
    gl.cancel_auto_merge(7).unwrap();

    let old = reads(vec![
        route("POST", format!("{path}/cancel_auto_merge"), 404, "{}"),
        route(
            "POST",
            format!("{path}/cancel_merge_when_pipeline_succeeds"),
            201,
            r#"{"status":"error","message":"too late"}"#,
        ),
        route(
            "PUT",
            format!("{path}/merge"),
            200,
            r#"{"state":"opened","merge_when_pipeline_succeeds":false}"#,
        ),
    ]);
    assert!(client(&old).cancel_auto_merge(7).unwrap_err().to_string().contains("too late"));
    assert!(client(&old).schedule_merge(7, &req).is_err());
}

#[test]
fn gitlab_offers_auto_merge_only_for_the_current_open_head_and_reports_a_fast_finish() {
    use murdock_core::forge::rules::Scheduled;
    for on in [true, false] {
        let mr = serde_json::json!({
            "iid": 7, "state": "opened", "source_branch": "feature", "target_branch": "main",
            "sha": "abcdabcdabcd", "draft": false, "merge_when_pipeline_succeeds": on,
            "detailed_merge_status": "ci_still_running", "author": {"username":"bob"},
        });
        let read = serde_json::json!({"data":{"project":{"mergeRequest":{
            "detailedMergeStatus":"CI_STILL_RUNNING", "state":"opened", "draft":false,
            "diffHeadSha":"abcdabcdabcd", "targetBranch":"main", "autoMergeEnabled":on,
            "mergeabilityChecks":[{"identifier":"CI_MUST_PASS","status":"FAILED"}],
        }}}});
        let path = format!("{P}/merge_requests/7");
        let server = serve(|_| {
            vec![
                route("GET", "/user", 200, USER),
                route("GET", P, 200, r#"{"merge_method":"merge","squash_option":"always"}"#),
                route("GET", &path, 200, mr.to_string()),
                route("GET", format!("{path}/approvals"), 200, "{}"),
                route("GET", format!("{path}/reviewers"), 200, "[]"),
                route("POST", "/graphql", 200, read.to_string()),
                route(
                    "PUT",
                    format!("{path}/merge"),
                    200,
                    r#"{"state":"merged","merge_when_pipeline_succeeds":false}"#,
                ),
            ]
        });
        let gl = client(&server);
        let mut pr = gl.get_pr(7).unwrap();
        let gates = gl.merge_rules(&pr).unwrap().unwrap();
        assert_eq!(gates.auto_merge, Some(on));
        assert_eq!(gates.can_schedule(), !on);
        pr.source_commit = Some("0123456789ab".into());
        // Behind, it is still shown as on, and never offered.
        assert_eq!(gl.merge_rules(&pr).unwrap().unwrap().auto_merge, on.then_some(true));
        let mut req = MergeRequest {
            head: Some("abcdabcdabcd".into()),
            close_source_branch: false,
            ..Default::default()
        };
        assert!(schedule(None, &gl, (7, "other"), &req, None).is_err());
        let result = schedule(None, &gl, (7, "main"), &req, None);
        if on {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), Scheduled::Merged);
        }
        req.head = Some("0123456789ab".into());
        assert!(schedule(None, &gl, (7, "main"), &req, None).is_err());
    }
}

/// One merge request as a generated host holds it: what each of two people was asked and answered.
#[derive(Clone, Copy)]
struct Answers {
    /// `None` where nobody asked them, else the state GitLab keeps of their review.
    asked: Option<&'static str>,
    approved: bool,
}

/// Everything a person can have been asked and have answered.
fn every_answer() -> Vec<Answers> {
    let asked = [None, Some("unreviewed"), Some("approved"), Some("requested_changes")];
    asked.into_iter().flat_map(|asked| [false, true].map(|approved| Answers { asked, approved })).collect()
}

/// Law: for one merge request the list, the catch-up, the branch's answer and the read of it alone say
/// the same approvals, the same reviewers and the same answer of mine. Over every pair of answers two
/// people can have given, me and somebody else.
#[test]
fn a_row_says_the_answers_a_read_of_it_alone_says() {
    use serde_json::{Value, json};
    const WHO: [&str; 2] = ["alice", "bob"];
    let every = every_answer();
    let held: Vec<[Answers; 2]> = every.iter().flat_map(|a| every.iter().map(|b| [*a, *b])).collect();
    let people = |of: &[Answers; 2]| WHO.into_iter().zip(*of).collect::<Vec<_>>();
    let mr = |i: usize| {
        let mut v: Value = serde_json::from_str(MR).unwrap();
        let asked: Vec<Value> = people(&held[i])
            .into_iter()
            .filter(|(_, a)| a.asked.is_some())
            .map(|(who, _)| json!({"id": 1, "username": who}))
            .collect();
        (v["iid"], v["source_branch"], v["reviewers"]) = (json!(i + 1), json!(format!("b{i}")), json!(asked));
        v
    };
    let rows: Vec<Value> = (0..held.len()).map(mr).collect();
    let nodes: Vec<Value> = held
        .iter()
        .enumerate()
        .map(|(i, of)| {
            let approved: Vec<_> =
                people(of).into_iter().filter(|(_, a)| a.approved).map(|(w, _)| json!({"username": w})).collect();
            let asked: Vec<_> = people(of)
                .into_iter()
                .filter_map(|(w, a)| Some((w, a.asked?.to_uppercase())))
                .map(|(w, s)| json!({"username": w, "mergeRequestInteraction": {"reviewState": s}}))
                .collect();
            json!({"iid": (i + 1).to_string(), "approvedBy": {"nodes": approved}, "reviewers": {"nodes": asked}})
        })
        .rev()
        .collect();
    let server = serve(|_| {
        let all = json!(rows).to_string();
        let mut r = vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                format!("{P}/merge_requests?state=opened&order_by=updated_at&per_page=100&page=1"),
                200,
                &all,
            ),
            route(
                "GET",
                format!(
                    "{P}/merge_requests?state=all&updated_after=1970-01-01T00%3A00%3A05Z&order_by=updated_at&per_page=100"
                ),
                200,
                &all,
            ),
            route(
                "POST",
                "/graphql",
                200,
                json!({"data": {"project": {"mergeRequests": {"nodes": nodes}}}}).to_string(),
            ),
        ];
        for (i, of) in held.iter().enumerate() {
            let at = format!("{P}/merge_requests/{}", i + 1);
            let approved: Vec<_> = people(of)
                .into_iter()
                .filter(|(_, a)| a.approved)
                .map(|(w, _)| json!({"user": {"username": w}}))
                .collect();
            let asked: Vec<_> = people(of)
                .into_iter()
                .filter_map(|(w, a)| Some(json!({"user": {"username": w}, "state": a.asked?})))
                .collect();
            r.push(route("GET", &at, 200, rows[i].to_string()));
            r.push(route(
                "GET",
                format!("{at}/approvals"),
                200,
                json!({"approved_by": approved}).to_string(),
            ));
            r.push(route("GET", format!("{at}/reviewers"), 200, json!(asked).to_string()));
            let by = format!(
                "{P}/merge_requests?state=all&source_branch=b{i}&order_by=updated_at&sort=desc&per_page=20"
            );
            r.push(route("GET", by, 200, json!([rows[i]]).to_string()));
        }
        r
    });
    let gl = client(&server);
    let list = gl.list_open_prs().unwrap();
    assert_eq!(list.len(), held.len());
    let asked = server.json("POST", "/graphql");
    assert_eq!(asked["variables"]["path"], "grp/widgets");
    assert_eq!(asked["variables"]["iids"].as_array().unwrap().len(), held.len());
    assert_eq!(server.seen.lock().unwrap().len(), 3, "the list, who I am, and one question for every row");
    let since = gl.prs_updated_since(5).unwrap().unwrap();
    for (i, of) in held.iter().enumerate() {
        let alone = gl.get_pr(i as u64 + 1).unwrap();
        assert_eq!(list[i], alone);
        assert_eq!(since[i], alone);
        assert_eq!(gl.pr_for_branch(&format!("b{i}")).unwrap().as_ref(), Some(&alone));
        // And it is what the two of them did.
        assert_eq!(alone.approvals, of.iter().filter(|a| a.approved).count() as u64);
        let mine = alone.reviewers.iter().find(|r| r.is_me);
        assert_eq!(mine.is_some(), of[0].asked.is_some() || of[0].approved);
        assert!(mine.is_none_or(|r| {
            (r.approved, r.changes_requested) == (of[0].approved, of[0].asked == Some("requested_changes"))
        }));
        assert!(!alone.partial);
    }
}

/// GitLab takes a hundred at a time, so a longer list is a question for each hundred, and an empty one
/// is none.
#[test]
fn a_long_list_asks_once_for_each_hundred() {
    let row = |i: usize| MR.replace(r#""iid":7"#, &format!(r#""iid":{i}"#));
    let page = |from: usize, to: usize| format!("[{}]", (from..to).map(row).collect::<Vec<_>>().join(","));
    let list =
        |n: usize| format!("{P}/merge_requests?state=opened&order_by=updated_at&per_page=100&page={n}");
    let node = |i: usize| {
        let by = r#"{"nodes":[{"username":"bob"}]}"#;
        let data = format!(r#"{{"iid":"{i}","approvedBy":{by},"reviewers":{{"nodes":[]}}}}"#);
        format!(r#"{{"data":{{"project":{{"mergeRequests":{{"nodes":[{data}]}}}}}}}}"#)
    };
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route("GET", list(1), 200, page(1, 101)),
            route("GET", list(2), 200, page(101, 102)),
            murdock_bitbucket::testing::route_then(
                "POST",
                "/graphql",
                &[(200, node(100).as_str()), (200, node(101).as_str())],
            ),
        ]
    });
    let prs = client(&server).list_open_prs().unwrap();
    assert_eq!(server.find_all("POST", "/graphql").len(), 2);
    let said: Vec<u64> = prs.iter().filter(|p| p.approvals == 1).map(|p| p.id).collect();
    assert_eq!(said, [100, 101]);
    // What GitLab left out of its answer is a row without one.
    assert_eq!(prs.iter().filter(|p| p.partial).count(), 99);

    let none = serve(|_| vec![route("GET", list(1), 200, "[]")]);
    assert!(client(&none).list_open_prs().unwrap().is_empty());
    assert_eq!(none.seen.lock().unwrap().len(), 1);
}

#[test]
fn a_list_stands_without_its_approvals_where_they_cannot_be_read() {
    let older = r#"{"errors":[{"message":"Field 'reviewState' doesn't exist on type 'UserMergeRequestInteraction'"}]}"#;
    let half = r#"{"data":{"project":{"mergeRequests":{"nodes":[{"iid":"7","approvedBy":null,
        "reviewers":{"nodes":[]}}]}}},"errors":[{"message":"not yours"}]}"#;
    for (status, said) in
        [(500, "{}"), (401, "{}"), (200, older), (200, half), (200, r#"{"data":{"project":null}}"#)]
    {
        let server = reads(vec![
            route(
                "GET",
                format!("{P}/merge_requests?state=opened&order_by=updated_at&per_page=100&page=1"),
                200,
                format!("[{MR}]"),
            ),
            route("POST", "/graphql", status, said),
        ]);
        let gl = client_as(&server, "glpat-stands");
        let rows = gl.list_open_prs().unwrap();
        let alone = gl.get_pr(7).unwrap();
        assert_eq!((rows.len(), rows[0].approvals, rows[0].partial), (1, 0, true), "{said}");
        assert_eq!((alone.approvals, alone.partial), (1, false));
    }
}

/// How often a GitLab that answers the question about who answered with `said` is asked it over three
/// lists read by two clients of one connection, and that each list still stands.
fn asked_over_three_lists(token: &str, status: u16, said: &str) -> usize {
    let server = reads(vec![
        route(
            "GET",
            format!("{P}/merge_requests?state=opened&order_by=updated_at&per_page=100&page=1"),
            200,
            format!("[{MR}]"),
        ),
        route("POST", "/graphql", status, said),
    ]);
    let (one, other) = (client_as(&server, token), client_as(&server, token));
    for gl in [&one, &one, &other] {
        let rows = gl.list_open_prs().unwrap();
        assert!(rows.len() == 1 && rows[0].partial, "{status} {said}");
    }
    server.find_all("POST", "/graphql").len()
}

#[test]
fn a_gitlab_that_will_not_run_the_question_is_asked_it_once() {
    let no_field = r#"{"errors":[{"message":"Field 'approvedBy' doesn't exist on type 'MergeRequest'",
        "path":["query","project","mergeRequests","nodes","approvedBy"],"extensions":{"code":"undefinedField"}}]}"#;
    let too_large =
        r#"{"errors":[{"message":"Query has complexity of 300, which exceeds max complexity of 250"}]}"#;
    for (status, said) in [(200, no_field), (200, too_large), (403, "{}"), (404, "{}")] {
        assert_eq!(asked_over_three_lists("glpat-refused", status, said), 1, "{status} {said}");
    }
}

#[test]
fn a_gitlab_that_could_not_answer_this_time_is_asked_again() {
    let halted = r#"{"data":null,"errors":[{"message":"Timeout on MergeRequest.approvedBy"}]}"#;
    for (status, said) in [(500, "{}"), (503, "{}"), (429, "{}"), (408, "{}"), (200, halted)] {
        assert_eq!(asked_over_three_lists("glpat-passing", status, said), 3, "{status} {said}");
    }
}

/// A branch's answer has the same two sides: without its approvals it says so.
#[test]
fn a_branchs_answer_without_its_approvals_says_so() {
    let server = serve(|_| {
        vec![
            route("GET", "/user", 200, USER),
            route(
                "GET",
                format!(
                    "{P}/merge_requests?state=all&source_branch=feature&order_by=updated_at&sort=desc&per_page=20"
                ),
                200,
                format!("[{MR}]"),
            ),
            route("GET", format!("{P}/merge_requests/7/approvals"), 500, "{}"),
        ]
    });
    assert!(client(&server).pr_for_branch("feature").unwrap().unwrap().partial);
}

#[test]
fn where_a_person_worked_lately_is_what_they_opened_and_what_they_review() {
    let one = |repo: &str, state: &str| {
        format!(
            r#"[{{"state":"{state}","updated_at":"2026-12-22T00:00:00Z","references":{{"full":"grp/sub/{repo}!7"}}}}]"#
        )
    };
    let server = serve(|_| {
        let of = |whose: &str| format!("/merge_requests?{whose}&order_by=updated_at&per_page=100");
        vec![
            route("GET", "/user", 200, USER),
            route("GET", of("scope=created_by_me"), 200, one("api", "opened")),
            route("GET", of("scope=all&reviewer_username=alice"), 200, one("web", "merged")),
        ]
    });
    let got = client(&server).touched().unwrap();
    let said: Vec<_> = got.iter().map(|t| (t.repo.full_name(), t.state, t.mine)).collect();
    assert_eq!(
        said,
        [("grp/sub/api".into(), PrState::Open, true), ("grp/sub/web".into(), PrState::Merged, false)]
    );
}

/// As gitlab.com answered on 2026-12-26: the address is the one of `full_path`, under the project's number.
#[test]
fn a_file_goes_into_the_projects_uploads() {
    let answer = r#"{"id":9,"alt":"Shot","url":"/uploads/0a1b/Shot.png","full_path":"/-/project/5/uploads/0a1b/Shot.png","markdown":"![Shot](/uploads/0a1b/Shot.png)"}"#;
    let server = serve(|_| vec![route("POST", format!("{P}/uploads"), 201, answer)]);
    let dir = tempfile::tempdir().unwrap();
    for name in ["Shot.png", "Chart.html"] {
        let file = dir.path().join(name);
        std::fs::write(&file, "the bytes").unwrap();
        let gl = client(&server);
        assert!(gl.takes_pictures());
        assert_eq!(gl.upload_picture(&file).unwrap(), "https://gitlab.com/-/project/5/uploads/0a1b/Shot.png");
    }
    let sent = server.find_all("POST", &format!("{P}/uploads"));
    assert_eq!(sent.len(), 2);
    assert!(
        sent[0].body.contains(r#"name="file"; filename="Shot.png""#) && sent[0].body.contains("the bytes")
    );
}

/// GitLab may have taken it, so it is not told as refused.
#[test]
fn an_answer_that_breaks_off_is_lost_and_no_refusal() {
    let server = reads(vec![route("POST", format!("{P}/merge_requests/7/approve"), 201, "{}").cut_off()]);
    let e = client(&server).approve(7, "abc").unwrap_err();
    assert!(ErrorKind::lost(&e) && !ErrorKind::refused(&e), "{e:#}");
}

/// A filter that asks who answered goes by the answers, which the list itself does not carry.
#[test]
fn a_filter_reads_the_answers_it_asks_about() {
    let row = |id: u64, reviewers: &str| {
        MR.replace(r#""iid":7"#, &format!(r#""iid":{id}"#))
            .replace(r#""draft":true"#, r#""draft":false"#)
            .replace(r#"{"username":"alice"}"#, r#"{"username":"dan"}"#)
            .replace(r#"[{"id":2,"username":"bob"},{"id":3,"username":"cat"}]"#, reviewers)
    };
    let me = r#"[{"id":1,"username":"alice"}]"#;
    let rows = format!("[{},{},{}]", row(1, me), row(2, me), row(3, "[]"));
    let node = |id: u64, by: &str| {
        format!(r#"{{"iid":"{id}","approvedBy":{{"nodes":[{by}]}},"reviewers":{{"nodes":[]}}}}"#)
    };
    // I approved the second one, and bob the third, which nobody asked him to.
    let nodes = [node(1, ""), node(2, r#"{"username":"alice"}"#), node(3, r#"{"username":"bob"}"#)].join(",");
    let server = reads(vec![
        route(
            "GET",
            format!("{P}/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=100&page=1"),
            200,
            &rows,
        ),
        route(
            "POST",
            "/graphql",
            200,
            format!(r#"{{"data":{{"project":{{"mergeRequests":{{"nodes":[{nodes}]}}}}}}}}"#),
        ),
    ]);
    let gl = client(&server);
    let ids = |asked: &str| -> Vec<u64> {
        let filter = murdock_core::forge::filter::Filter::parse(asked);
        gl.list_prs(&filter, 50).unwrap().iter().map(|p| p.id).collect()
    };
    assert_eq!(ids("is:open review-requested:@me"), [1]);
    assert_eq!(ids("is:open -review-requested:@me"), [2, 3]);
    assert_eq!(ids("is:open reviewer:bob"), [3]);
    assert_eq!(ids("is:open"), [1, 2, 3]);
}

#[test]
fn the_declined_ones_of_a_branch_are_asked_for_by_the_branch() {
    let of = format!(
        "{P}/merge_requests?state=closed&source_branch=feature&order_by=updated_at&sort=desc&per_page=100&page=1"
    );
    let server = reads(vec![route("GET", of, 200, "[]")]);
    assert!(client(&server).declined_from("feature").unwrap().is_empty());
}

#[test]
fn the_commits_of_a_merge_request_are_read_and_no_answer_is_an_error() {
    let of = format!("{P}/merge_requests/7/commits?per_page=100&page=1");
    let server = reads(vec![route("GET", of, 200, r#"[{"id":"aaaa"},{"id":"bbbb"}]"#)]);
    assert_eq!(client(&server).commits_of(7).unwrap(), ["aaaa", "bbbb"]);
    assert!(client(&server).commits_of(8).is_err());
}
