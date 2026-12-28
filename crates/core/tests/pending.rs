//! The local review batch: stored per target, submitted through the Forge default.

use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{CreatePr, Forge, InlineAnchor, Landed, NewComment, NewReview, ProviderKind};
use murdock_core::review::Scope;
use murdock_core::review::pending::{Library, PendingComments};
use murdock_core::review::private::Owner;

#[test]
fn default_submit_review_posts_each_comment_in_order() {
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let pr = forge.create_pr(&CreatePr { title: "t".into(), ..opens("feat", "main") }).unwrap();
    let batch = vec![
        NewComment { body: "first".into(), inline: None, parent: None, head: None },
        NewComment {
            body: "second".into(),
            inline: Some(InlineAnchor::line("a.rs", Some(3), None)),
            parent: None,
            head: Some("abc123abc123".into()),
        },
    ];
    let mut heard = 0;
    let review = NewReview { comments: &batch, summary: Some("third"), verdict: None };
    let mut landed = |_: Landed| {
        heard += 1;
        Ok(())
    };
    forge.submit_review(pr.id, &review, &mut landed).unwrap();
    assert_eq!(heard, 3);
    let posted = forge.comments(pr.id).unwrap();
    assert_eq!(posted.len(), 3);
    assert_eq!(posted[0].body, "first");
    assert_eq!(posted[1].body, "second");
    assert_eq!(posted[1].inline.as_ref().unwrap().to, Some(3));
    assert!(posted.iter().all(|c| !c.pending));
}

#[test]
fn pending_batch_round_trips_by_target() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::of(tmp.path(), &Owner::local());
    let scope = Scope::PullRequest(7);
    assert!(lib.load(&scope).unwrap().is_none());
    let mut doc = PendingComments::default();
    doc.comments.push(NewComment { body: "hold this".into(), inline: None, parent: Some(4), head: None });
    let path = lib.save(&scope, &doc).unwrap();
    assert!(path.ends_with("murdock/pending-comments/local/pull-request-7.json"), "{}", path.display());
    assert_eq!(lib.load(&scope).unwrap().unwrap(), doc);
}

#[test]
fn a_batch_that_stops_keeps_what_did_not_land_and_what_was_added_meanwhile() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, scope) = (Library::of(tmp.path(), &Owner::local()), Scope::PullRequest(1));
    let comment = |body: &str| NewComment { body: body.into(), inline: None, parent: None, head: None };
    lib.edit(&scope, |b| {
        b.comments.extend([comment("a"), comment("b")]);
        Ok(())
    })
    .unwrap();
    let forge = FakeForge::new(ProviderKind::Bitbucket);
    let pr = forge.create_pr(&CreatePr { title: "t".into(), ..opens("feat", "main") }).unwrap();
    forge.fail_next("comment", 2, "timeout");
    let batch = lib.load(&scope).unwrap().unwrap().comments;
    let landed = &mut |what: Landed| {
        lib.edit(&scope, |b| {
            b.comments.push(comment("added"));
            Ok(())
        })?;
        lib.edit(&scope, |b| {
            b.landed(what);
            Ok(())
        })?;
        Ok(())
    };
    forge
        .submit_review(pr.id, &NewReview { comments: &batch, summary: None, verdict: None }, landed)
        .unwrap_err();
    let left: Vec<String> = lib.load(&scope).unwrap().unwrap().comments.into_iter().map(|c| c.body).collect();
    assert_eq!(left, ["b", "added"]);
}
