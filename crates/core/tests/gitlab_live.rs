//! The GitLab adapter against a real project: every write Murdock makes on a merge request,
//! each undone where it can be. Ignored by default; run it with a token and a merge request
//! the token may write to:
//!
//! ```sh
//! GITLAB_LIVE_TOKEN=$(secret-tool lookup service murdock username connection/gitlab) \
//! GITLAB_LIVE_REPO=GROUP/PROJECT GITLAB_LIVE_MR=1 GITLAB_LIVE_PATH=src/greet.py \
//!   cargo test -p murdock-core --test gitlab_live -- --ignored --nocapture
//! ```

use murdock_core::config::{ProviderAuth, RepoRef};
use murdock_core::forge::gitlab::GitLab;
use murdock_core::forge::{
    CommentOn, Forge, InlineAnchor, NewComment, NewReview, Posting, ProviderKind, ReadAt,
};

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"))
}

fn live() -> GitLab {
    let (workspace, repo) =
        env("GITLAB_LIVE_REPO").rsplit_once('/').map(|(w, r)| (w.to_string(), r.to_string())).unwrap();
    let auth = ProviderAuth { token: Some(env("GITLAB_LIVE_TOKEN")), ..Default::default() };
    GitLab::from_auth(RepoRef { provider: Some(ProviderKind::GitLab), workspace, repo }, &auth).unwrap()
}

#[test]
#[ignore = "talks to gitlab.com; set GITLAB_LIVE_* and pass --ignored"]
fn every_write_on_a_real_merge_request() {
    let gl = live();
    let id: u64 = env("GITLAB_LIVE_MR").parse().unwrap();
    let path = env("GITLAB_LIVE_PATH");

    let me = gl.me().expect("who the token is");
    println!("me: {}", me.name);
    let pr = gl.get_pr(id).unwrap();
    println!("!{id}: {} {} → {} draft={}", pr.title, pr.source_branch, pr.destination_branch, pr.draft);

    let members = gl.members().unwrap();
    println!("members: {:?}", members.iter().map(|m| &m.handle).collect::<Vec<_>>());
    println!("builds: {:?}", gl.builds(id).unwrap().iter().map(|b| (&b.name, b.state)).collect::<Vec<_>>());

    // Comments: on the change, on a line, a reply, an edit, resolve and reopen, delete.
    let general =
        gl.comment(Posting::for_a_test(), id, "live: a comment on the change", &CommentOn::Change).unwrap();
    let line = InlineAnchor::line(&path, Some(2), None);
    let was = ReadAt::new(pr.source_commit.clone().unwrap(), &pr.destination_branch);
    let on = CommentOn::line(line.clone(), Some(&was)).unwrap();
    let inline = gl.comment(Posting::for_a_test(), id, "live: a comment on line 2", &on).unwrap();
    assert_eq!(inline.inline.as_ref().map(|a| a.to), Some(Some(2)));
    let reply = gl.comment(Posting::for_a_test(), id, "live: a reply", &CommentOn::Reply(inline.id)).unwrap();
    assert_eq!(reply.parent, Some(inline.id));
    gl.update_comment(id, general.id, "live: edited").unwrap();
    gl.resolve_comment(id, inline.id, true).unwrap();
    let read = gl.comments(id).unwrap();
    assert!(read.iter().find(|c| c.id == inline.id).unwrap().resolved);
    assert_eq!(read.iter().find(|c| c.id == reply.id).unwrap().parent, Some(inline.id));
    assert_eq!(read.iter().find(|c| c.id == general.id).unwrap().body, "live: edited");
    gl.resolve_comment(id, inline.id, false).unwrap();
    assert!(!gl.comments(id).unwrap().iter().find(|c| c.id == inline.id).unwrap().resolved);

    // A review: drafted and published in one go.
    let on_line = NewComment {
        body: "live: review on a line".into(),
        inline: Some(line.clone()),
        parent: None,
        head: Some(was),
    };
    let reply = NewComment { parent: Some(inline.id), ..NewComment::general("live: review reply") };
    let review =
        NewReview { comments: &[on_line, reply], summary: Some("live: review summary"), verdict: None };
    gl.submit_review(id, &review, &mut |_| Ok(())).unwrap();
    let after = gl.comments(id).unwrap();
    assert!(after.iter().any(|c| c.body == "live: review on a line" && c.inline.is_some()));
    // Deleting a note needs Work Item: Delete on a fine-grained token; without it, say so.
    let mut deleted = true;
    for c in gl.comments(id).unwrap().iter().filter(|c| c.body.starts_with("live:")) {
        if let Err(e) = gl.delete_comment(id, c.id) {
            println!("delete refused: {e:#}");
            deleted = false;
            break;
        }
    }
    if deleted {
        assert!(!gl.comments(id).unwrap().iter().any(|c| c.body.starts_with("live:")));
    }

    // Text and draft.
    let title = pr.title.clone();
    assert!(gl.set_draft(id, true).unwrap().draft);
    let p = gl.update_pr_text(id, Some(&format!("{title} (live)")), None).unwrap();
    assert!(p.draft && p.title.ends_with("(live)"), "{}", p.title);
    let p = gl.set_draft(id, false).unwrap();
    assert!(!p.draft);
    gl.update_pr_text(id, Some(&title), Some(&pr.description)).unwrap();

    // Reviewers: me, then nobody.
    let my_name = gl.signs_as().expect("who the token is").name;
    let mine = members.iter().find(|m| m.handle.trim_start_matches('@') == my_name);
    let mine = mine.expect("the token is a person's, who is a member of the project").id.as_str();
    assert!(gl.set_reviewers(id, &[mine]).unwrap().pr.reviewer_is_me);
    assert!(gl.set_reviewers(id, &[]).unwrap().pr.reviewers.is_empty());

    // Approve and take it back. A project that forbids approving your own merge request
    // refuses this; say so rather than fail the rest.
    match gl.approve(id, pr.source_commit.as_deref().unwrap()) {
        Ok(()) => {
            assert_eq!(gl.get_pr(id).unwrap().approvals, 1);
            gl.unapprove(id).unwrap();
            assert_eq!(gl.get_pr(id).unwrap().approvals, 0);
        }
        Err(e) => println!("approve refused (author approval off?): {e:#}"),
    }

    // Retarget there and back.
    let dest = pr.destination_branch.clone();
    assert_eq!(gl.update_pr_destination(id, &dest).unwrap().destination_branch, dest);

    // A picture into the project's uploads.
    let png = std::env::temp_dir().join("murdock-live.png");
    std::fs::write(&png, PNG).unwrap();
    let url = gl.upload_picture(&png).unwrap();
    println!("uploaded: {url}");
    assert!(url.contains("/uploads/"));
}

/// A 1×1 transparent PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00,
    0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01,
    0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Every kind of line and range, alone and in a review, on a merge request (`GITLAB_LIVE_LINES`)
/// that renames a file of rows 1 to 60 (`GITLAB_LIVE_PATH`, its new name), adds two lines after
/// row 5, removes row 20 and rewrites row 30.
#[test]
#[ignore = "talks to gitlab.com; set GITLAB_LIVE_* and pass --ignored"]
fn a_line_comment_reads_back_as_it_was_written() {
    let gl = live();
    let id: u64 = env("GITLAB_LIVE_LINES").parse().unwrap();
    let pr = gl.get_pr(id).unwrap();
    let head = Some(ReadAt::new(pr.source_commit.unwrap(), pr.destination_branch));
    let at = |to, from, start_to, start_from| InlineAnchor {
        path: env("GITLAB_LIVE_PATH"),
        to,
        from,
        start_to,
        start_from,
    };
    let lines = [
        ("an added line", at(Some(6), None, None, None)),
        ("a line beside a change", at(Some(8), None, None, None)),
        ("a line far from any change", at(Some(45), None, None, None)),
        ("a removed line", at(None, Some(20), None, None)),
        ("two added lines", at(Some(7), None, Some(6), None)),
        ("from an unchanged line to an added one", at(Some(7), None, Some(4), None)),
        ("from an unchanged line to a removed one", at(None, Some(20), None, Some(18))),
        ("lines far from any change", at(Some(50), None, Some(45), None)),
    ];
    let review: Vec<NewComment> = lines
        .iter()
        .map(|(what, a)| NewComment {
            body: format!("live: review, {what}"),
            inline: Some(a.clone()),
            parent: None,
            head: head.clone(),
        })
        .collect();
    for (what, a) in &lines {
        let on = CommentOn::line(a.clone(), head.as_ref()).unwrap();
        let c = gl
            .comment(Posting::for_a_test(), id, &format!("live: {what}"), &on)
            .unwrap_or_else(|e| panic!("{what}: {e:#}"));
        assert_eq!(c.inline.as_ref(), Some(a), "{what}");
    }
    gl.submit_review(id, &NewReview { comments: &review, summary: None, verdict: None }, &mut |_| Ok(()))
        .unwrap();
    let read = gl.comments(id).unwrap();
    for (what, a) in &lines {
        for body in [format!("live: {what}"), format!("live: review, {what}")] {
            let c = read.iter().find(|c| c.body == body).unwrap_or_else(|| panic!("{body}: not there"));
            assert_eq!(c.inline.as_ref(), Some(a), "{body}");
        }
    }
    // A file GitLab shows no line of, so it cannot hold a comment: refused, and no draft stays.
    let nowhere = NewComment {
        body: "live: nowhere".into(),
        inline: Some(InlineAnchor::line("not-in-the-change.txt", Some(1), None)),
        parent: None,
        head,
    };
    for sent in [
        gl.comment(Posting::for_a_test(), id, &nowhere.body, &nowhere.on().unwrap()).map(drop),
        gl.submit_review(
            id,
            &NewReview { comments: std::slice::from_ref(&nowhere), summary: None, verdict: None },
            &mut |_| Ok(()),
        )
        .map(drop),
    ] {
        let why = sent.unwrap_err().to_string();
        assert!(why.contains("not-in-the-change.txt:1"), "{why}");
    }
}

/// Open, refresh, CI, close and merge on two throwaway branches the caller pushed
/// (`GITLAB_LIVE_CLOSE`, `GITLAB_LIVE_MERGE`, each one commit ahead of main).
#[test]
#[ignore = "talks to gitlab.com; set GITLAB_LIVE_* and pass --ignored"]
fn a_merge_request_from_open_to_merged() {
    use murdock_core::forge::{BuildState, CreatePr, MergeRequest, MergeStrategy, PrState};
    let gl = live();
    gl.warm();
    println!(
        "merges offered: {:?} (read: {})",
        gl.capabilities().merge_strategies,
        gl.capabilities().strategies_read
    );
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 5;
    let open = |branch: &str, draft: bool| {
        gl.create_pr(&CreatePr {
            source_branch: branch.into(),
            destination_branch: "main".into(),
            title: format!("live: {branch}"),
            description: "Opened by Murdock's live test; it closes or merges this itself.".into(),
            draft,
            stays: false,
        })
        .unwrap()
    };

    // Closed without merging.
    let a = open(&env("GITLAB_LIVE_CLOSE"), true);
    assert!(a.draft && a.state == PrState::Open);
    let changed = gl.prs_updated_since(since).unwrap().expect("a catch-up answer");
    assert!(changed.iter().any(|p| p.id == a.id), "the new MR is in what changed");
    let closed = gl.decline(a.id, None).unwrap();
    assert_eq!(closed.state, PrState::Declined);

    // CI on the branch to be merged: follow a pipeline to the end, read a job's log.
    let branch = env("GITLAB_LIVE_MERGE");
    let id = std::env::var("GITLAB_LIVE_PIPELINE").expect("GITLAB_LIVE_PIPELINE, a pipeline to follow");
    let mut run = gl.ci_run(&id).unwrap();
    for _ in 0..60 {
        if run.done {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
        run = gl.ci_run(&run.id).unwrap();
    }
    println!(
        "pipeline {}: {:?}, steps {:?}",
        run.id,
        run.state,
        run.steps.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    assert_eq!(run.state, BuildState::Passed);
    let log = gl.ci_log(&run.id, &run.steps[0].id).unwrap();
    assert!(log.contains("running tests"), "{log}");

    // Merged, squashed, the branch removed.
    let b = open(&branch, false);
    let builds = gl.builds(b.id).unwrap();
    println!("builds on !{}: {:?}", b.id, builds.iter().map(|b| (&b.name, b.state)).collect::<Vec<_>>());
    let mut merged = None;
    for _ in 0..12 {
        let request = MergeRequest {
            strategy: MergeStrategy::Squash,
            message: None,
            close_source_branch: true,
            head: None,
            ..Default::default()
        };
        match murdock_core::forge::rules::merge_into(&gl, b.id, &b.destination_branch, &request).one() {
            Ok(p) => {
                merged = Some(p);
                break;
            }
            // GitLab takes a moment to work out whether a new MR can be merged.
            Err(e) => {
                println!("not yet: {e:#}");
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        }
    }
    let merged = merged.expect("merged");
    assert_eq!(merged.state, PrState::Merged);
    assert!(merged.merge_commit.is_some());
    println!("merged !{} as {:?}", merged.id, merged.merge_commit);
}

/// Reads only. GitLab takes the question a list asks about who answered, and a row then says what a read
/// of the merge request alone says. Needs `GITLAB_LIVE_TOKEN` and `GITLAB_LIVE_REPO`.
#[test]
#[ignore = "talks to gitlab.com; set GITLAB_LIVE_* and pass --ignored"]
fn a_list_says_who_answered() {
    use murdock_core::forge::filter::Filter;
    use murdock_core::forge::{PrState, PullRequest};
    let gl = live();
    let week =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 7 * 86400;
    let lists = [
        ("open", gl.list_open_prs().unwrap()),
        ("since", gl.prs_updated_since(week).unwrap().expect("a catch-up answer")),
        ("filter", gl.list_prs(&Filter::default(), 20).unwrap()),
    ];
    let said = |p: &PullRequest| (p.approvals, p.reviewers.clone(), p.reviewer_is_me, p.approved_by_me());
    let mut alone = std::collections::HashMap::new();
    for (list, rows) in &lists {
        println!(
            "{list}: {} rows, {} open, {} approvals, {} with reviewers",
            rows.len(),
            rows.iter().filter(|p| p.state == PrState::Open).count(),
            rows.iter().map(|p| p.approvals).sum::<u64>(),
            rows.iter().filter(|p| !p.reviewers.is_empty()).count()
        );
        for row in rows {
            assert!(!row.partial, "{list}: !{} does not say who answered", row.id);
            let alone = alone.entry(row.id).or_insert_with(|| gl.get_pr(row.id).unwrap());
            assert_eq!(said(row), said(alone), "{list}: !{}", row.id);
        }
    }
    assert!(!alone.is_empty(), "no merge request to compare");
}
