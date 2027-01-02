use murdock_core::forge::artifacts::{self, Kind};
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::fake::opens;
use murdock_core::forge::{CreatePr, Forge as _, ProviderKind};

fn host(kind: ProviderKind) -> (FakeForge, u64) {
    let f = FakeForge::new(kind);
    let req = CreatePr { title: "A".into(), ..opens("a", "main") };
    let id = f.create_pr(&req).unwrap().id;
    (f, id)
}

fn files() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("shot.png"), [137, 80, 78, 71, 13, 10, 26, 10]).unwrap();
    std::fs::write(dir.path().join("perf.md"), "# Faster\n\n![before](shot.png)\n\nBy a third.").unwrap();
    std::fs::write(
        dir.path().join("chart.html"),
        "<h1>Chart</h1><img src=\"shot.png\"><script>draw()</script><p>Bars</p>",
    )
    .unwrap();
    dir
}

#[test]
fn on_a_host_without_its_own_each_is_one_comment_edited_in_place() {
    let (f, pr) = host(ProviderKind::Bitbucket);
    let dir = files();
    assert!(!f.native_artifacts());
    let one = artifacts::publish(&f, pr, &dir.path().join("perf.md"), "Perf", Some("abc1234")).unwrap();
    assert!(one.made);
    // Its picture went up, and the comment points at where.
    assert!(one.artifact.body.contains("](https://bitbucket.org/"), "{}", one.artifact.body);
    assert!(!one.artifact.body.contains("](shot.png)"));
    std::fs::write(dir.path().join("perf.md"), "# Faster still").unwrap();
    let two = artifacts::publish(&f, pr, &dir.path().join("perf.md"), "Perf", Some("def5678")).unwrap();
    assert!(!two.made, "the same name is replaced");
    assert_eq!(two.artifact.comment, one.artifact.comment, "in the same comment");
    let page = artifacts::publish(&f, pr, &dir.path().join("chart.html"), "Chart", None).unwrap();
    assert!(page.page_refused.is_none());
    assert!(page.artifact.page.as_deref().is_some_and(|p| p.ends_with("Chart.html")));
    let all = artifacts::list(&f, pr, None).unwrap();
    assert_eq!(all.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Perf", "Chart"]);
    assert_eq!((all[0].body.as_str(), all[0].commit.as_deref()), ("# Faster still", Some("def5678")));
    // A page that went up is not in its comment, which says where it is.
    assert_eq!(all[1].kind, Kind::Html);
    assert_eq!(all[1].body, "");
    assert!(all[1].page.is_some());
    assert_eq!(artifacts::remove(&f, pr, "Perf").unwrap(), 1);
    let left = artifacts::list(&f, pr, None).unwrap();
    assert_eq!(left.len(), 1);
    assert!(artifacts::remove(&f, pr, "Perf").is_err(), "no second time");
}

#[test]
fn on_github_the_host_keeps_them_and_a_page_carries_its_pictures() {
    let (f, pr) = host(ProviderKind::GitHub);
    let dir = files();
    assert!(f.native_artifacts());
    // A Markdown artifact's pictures go up before it, and without one of them it does not.
    f.fail_next("upload_picture", 1, "404");
    let refused = artifacts::publish(&f, pr, &dir.path().join("perf.md"), "Perf", None).unwrap_err();
    assert!(format!("{refused:#}").contains("HTML page"), "{refused:#}");
    assert!(format!("{refused:#}").contains("nothing was sent"), "{refused:#}");
    assert!(artifacts::list(&f, pr, None).unwrap().is_empty());
    // One before it did, and stays.
    for name in ["one.png", "two.png"] {
        std::fs::write(dir.path().join(name), [b"\x89PNG", name.as_bytes()].concat()).unwrap();
    }
    std::fs::write(dir.path().join("both.md"), "![](one.png) ![](two.png)").unwrap();
    f.fail_next("upload_picture", 2, "404");
    let refused = artifacts::publish(&f, pr, &dir.path().join("both.md"), "Both", None).unwrap_err();
    let says = format!("{refused:#}");
    assert!(says.contains("on the host already: one.png at https://"), "{says}");
    let perf = artifacts::publish(&f, pr, &dir.path().join("perf.md"), "Perf", None).unwrap();
    assert!(perf.artifact.body.contains("![before](https://"), "{}", perf.artifact.body);
    artifacts::remove(&f, pr, "Perf").unwrap();
    let page = artifacts::publish(&f, pr, &dir.path().join("chart.html"), "Chart", Some("abc1234")).unwrap();
    assert!(page.made);
    assert!(page.artifact.body.contains("src=\"data:image/png;base64,"), "the picture is inside the page");
    assert!(
        page.artifact.body.contains("<script>draw()</script>"),
        "kept as written, to run where it is shown"
    );
    let again = artifacts::publish(&f, pr, &dir.path().join("chart.html"), "Chart", Some("def5678")).unwrap();
    assert!(!again.made);
    let all = artifacts::list(&f, pr, None).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].commit.as_deref(), Some("def5678"));
    assert!(all[0].behind(Some("abc1234ffff")) && !all[0].behind(Some("def5678aaaa")));
    assert!(artifacts::publish(&f, pr, &dir.path().join("chart.html"), "12", None).is_err(), "not a name");
    artifacts::remove(&f, pr, "Chart").unwrap();
    assert!(artifacts::list(&f, pr, None).unwrap().is_empty());
}

#[test]
fn a_teammates_artifact_of_the_same_name_is_left_as_it_is() {
    let (f, pr) = host(ProviderKind::Bitbucket);
    let dir = files();
    let theirs = artifacts::comment_text(
        &artifacts::NewArtifact {
            name: "Perf".into(),
            kind: Kind::Markdown,
            body: "Theirs".into(),
            commit: None,
        },
        None,
    );
    let carla = f.comment_as("carla", pr, &theirs, None);
    let mine = artifacts::publish(&f, pr, &dir.path().join("perf.md"), "Perf", None).unwrap();
    assert!(mine.made, "a name another person used is a new comment of mine");
    assert_ne!(mine.artifact.comment, Some(carla.id));
    let all = artifacts::list(&f, pr, None).unwrap();
    assert_eq!(all.len(), 2, "both show, each with its author");
    assert!(f.comments_of(pr).iter().any(|c| c.id == carla.id && c.body == theirs));
    artifacts::remove(&f, pr, "Perf").unwrap();
    assert!(f.comments_of(pr).iter().any(|c| c.id == carla.id && !c.deleted), "theirs stays");
    let err = artifacts::remove(&f, pr, "Perf").unwrap_err();
    assert!(format!("{err:#}").contains("carla"), "{err:#}");
}

#[test]
fn a_page_the_host_refuses_for_another_reason_stops_the_write() {
    let (f, pr) = host(ProviderKind::Bitbucket);
    let dir = files();
    f.refuse_next("upload_picture", 1, "503 the adapter is down");
    let err = artifacts::publish(&f, pr, &dir.path().join("chart.html"), "Chart", None);
    assert!(err.is_err(), "a refusal that is not about the file stops the write: {err:?}");
    assert!(artifacts::list(&f, pr, None).unwrap().is_empty(), "and nothing was sent");
}

#[test]
fn a_markdown_artifacts_pictures_are_the_ones_it_shows() {
    let (f, pr) = host(ProviderKind::Bitbucket);
    let dir = files();
    let publish = |text: &str| {
        std::fs::write(dir.path().join("a.md"), text).unwrap();
        artifacts::publish(&f, pr, &dir.path().join("a.md"), "A", None).unwrap().artifact.body
    };
    let titled = publish("![a](shot.png \"Before\") and ![b](<shot.png>)");
    assert!(
        !titled.contains("(shot.png")
            && !titled.contains("<shot.png")
            && titled.matches("https://").count() == 2,
        "{titled}"
    );
    assert!(titled.contains(" \"Before\")"), "{titled}");
    let linked = publish("[![a](shot.png)](shot.png) and [all of it](shot.png)");
    assert!(!linked.contains("](shot.png)") && linked.matches("https://").count() == 3, "{linked}");
    let sent = f.calls("upload_picture");
    let code = "```\n![a](shot.png)\n```\nand `![a](shot.png)`";
    assert_eq!(publish(code), code);
    assert_eq!(f.calls("upload_picture"), sent, "code shows no picture");
}
